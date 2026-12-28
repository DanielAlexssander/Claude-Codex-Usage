//! Lado do app na leitura das telas: mantém um único processo auxiliar (ver `console`), pede os
//! terminais de cada rodada e lida com o que dá errado. Um console travado fica de fora por um
//! tempo em vez de apagar todos os outros.

use crate::console::{ConsoleSnapshot, Request, MAX_PIDS, SNAPSHOT_FLAG};
use crate::console_input::KeyInput;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Prazo de uma rodada inteira.
const DEADLINE: Duration = Duration::from_secs(3);
/// Silêncio que mostra que um terminal travou a leitura. Uma normal leva milissegundos.
const STALL: Duration = Duration::from_secs(1);
/// Quanto tempo um terminal que travou a leitura fica de fora: pouco na primeira vez (o console podia
/// estar abrindo ou fechando), mais se ele trava de novo na volta.
const FIRST_EXCLUSION: Duration = Duration::from_secs(5);
const EXCLUSION: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiveError {
    TimedOut,
    /// o auxiliar encerrou
    Closed,
    /// linha que não é uma resposta
    Invalid(String),
}

/// Um auxiliar em execução. Ao ser descartado, o processo é encerrado.
pub trait Helper {
    fn send(&mut self, request: &Request) -> io::Result<()>;
    fn receive(&mut self, timeout: Duration) -> Result<ConsoleSnapshot, ReceiveError>;
}

/// O que uma rodada conseguiu ler.
#[derive(Debug, Default)]
pub struct Round {
    pub snapshots: Vec<ConsoleSnapshot>,
    /// o que deu errado, para o log (nunca traz conteúdo de tela)
    pub problem: Option<String>,
}

pub struct ScreenReader<H> {
    helper: Option<H>,
    /// terminais que travaram a leitura e até quando ficam de fora
    excluded: HashMap<u32, Instant>,
    /// quem não coube na última rodada: vai na frente da próxima
    behind: Vec<u32>,
}

impl<H> Default for ScreenReader<H> {
    fn default() -> Self {
        Self { helper: None, excluded: HashMap::new(), behind: Vec::new() }
    }
}

/// Por que o pedido ao auxiliar não foi até o fim.
enum Interrupted {
    /// o primeiro pendente não respondeu
    Stalled,
    /// a rodada acabou antes de todos responderem, sem ninguém travado
    OutOfTime,
    Died(String),
}

impl<H: Helper> ScreenReader<H> {
    /// Lê os terminais `pids`, iniciando o auxiliar se preciso. O que não for respondido fica de
    /// fora do resultado.
    pub fn read(&mut self, pids: &[u32], now: Instant, mut start: impl FnMut() -> io::Result<H>) -> Round {
        let mut pending = self.queue(pids, now);
        let mut round = Round::default();
        let deadline = Instant::now() + DEADLINE;
        // quantos faltavam quando o auxiliar morreu pela última vez
        let mut left_at_death = None;
        while !pending.is_empty() {
            match self.exchange(&mut pending, &mut round, deadline, &mut start) {
                Ok(()) => {}
                Err(Interrupted::Stalled) => {
                    self.helper = None;
                    // o auxiliar responde em ordem: o primeiro sem resposta é o que travou
                    let stalled = pending.remove(0);
                    self.exclude(stalled, now, &mut round);
                }
                Err(Interrupted::OutOfTime) => {
                    // as respostas que ainda viriam se misturariam às da próxima rodada
                    self.helper = None;
                    round.problem = Some(format!("não deu tempo de ler {} terminais", pending.len()));
                    self.behind = pending;
                    break;
                }
                Err(Interrupted::Died(why)) => {
                    // morre quando o console a que estava acoplado fecha: tenta de novo, enquanto avançar
                    self.helper = None;
                    if left_at_death == Some(pending.len()) {
                        round.problem = Some(why);
                        break;
                    }
                    left_at_death = Some(pending.len());
                }
            }
        }
        for snapshot in &round.snapshots {
            self.excluded.remove(&snapshot.pid);
        }
        round
    }

    /// Quem ler nesta rodada: primeiro os que ficaram para trás na anterior.
    fn queue(&mut self, pids: &[u32], now: Instant) -> Vec<u32> {
        let behind = std::mem::take(&mut self.behind);
        let (first, rest): (Vec<u32>, Vec<u32>) =
            pids.iter().filter(|&&pid| !self.is_excluded(pid, now)).partition(|pid| behind.contains(pid));
        first.into_iter().chain(rest).take(MAX_PIDS).collect()
    }

    /// Digita no terminal. Depois que o pedido saiu não há segunda tentativa: as teclas podem já ter
    /// chegado, e repetir mandaria tudo duas vezes.
    pub fn type_keys(
        &mut self,
        pid: u32,
        keys: Vec<KeyInput>,
        mut start: impl FnMut() -> io::Result<H>,
    ) -> Result<bool, String> {
        let request = Request::Type { pid, keys };
        // um auxiliar que morreu parado só é percebido ao enviar: aí nada chegou, e outro assume
        let sent = self.helper.as_mut().is_some_and(|helper| helper.send(&request).is_ok());
        if !sent {
            let mut helper = start().map_err(|e| format!("não foi possível iniciar o leitor: {e}"))?;
            helper.send(&request).map_err(|e| format!("leitor encerrado: {e}"))?;
            self.helper = Some(helper);
        }
        let Some(helper) = self.helper.as_mut() else { return Ok(false) };
        let deadline = Instant::now() + DEADLINE;
        loop {
            match helper.receive(deadline.saturating_duration_since(Instant::now())) {
                Ok(ConsoleSnapshot { pid: from, typed: Some(typed), .. }) if from == pid => return Ok(typed),
                Ok(_) | Err(ReceiveError::Invalid(_)) => {}
                Err(e) => {
                    self.helper = None;
                    return Err(format!("sem resposta do terminal {pid}: {e:?}"));
                }
            }
        }
    }

    /// Pede os pendentes e recolhe as respostas até acabar, travar ou o auxiliar morrer.
    fn exchange(
        &mut self,
        pending: &mut Vec<u32>,
        round: &mut Round,
        deadline: Instant,
        start: &mut impl FnMut() -> io::Result<H>,
    ) -> Result<(), Interrupted> {
        if self.helper.is_none() {
            let helper = start().map_err(|e| Interrupted::Died(format!("não foi possível iniciar o leitor: {e}")))?;
            self.helper = Some(helper);
        }
        let Some(helper) = self.helper.as_mut() else { return Ok(()) };
        helper.send(&Request::Read(pending.clone())).map_err(|e| Interrupted::Died(format!("leitor encerrado: {e}")))?;
        while !pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            match helper.receive(left.min(STALL)) {
                // resposta atrasada ou de um pid que não foi pedido é ignorada
                Ok(snapshot) => {
                    if let Some(i) = pending.iter().position(|&pid| pid == snapshot.pid) {
                        pending.remove(i);
                        round.snapshots.push(snapshot);
                    }
                }
                Err(ReceiveError::Invalid(why)) => round.problem = Some(why),
                Err(ReceiveError::TimedOut) if left < STALL => return Err(Interrupted::OutOfTime),
                Err(ReceiveError::TimedOut) => return Err(Interrupted::Stalled),
                Err(ReceiveError::Closed) => return Err(Interrupted::Died("o leitor encerrou sozinho".into())),
            }
        }
        Ok(())
    }

    fn is_excluded(&self, pid: u32, now: Instant) -> bool {
        self.excluded.get(&pid).is_some_and(|&until| now < until)
    }

    fn exclude(&mut self, pid: u32, now: Instant, round: &mut Round) {
        // quem volta a responder sai da lista: se ainda está nela, travou de novo
        let again = self.excluded.contains_key(&pid);
        self.excluded.insert(pid, now + if again { EXCLUSION } else { FIRST_EXCLUSION });
        // avisa só na primeira vez, para não encher o log
        if !again {
            round.problem = Some(format!("o terminal do processo {pid} não respondeu; fica de fora por alguns segundos"));
        }
    }
}

/// O auxiliar de verdade: um processo com os pedidos no stdin e as respostas no stdout.
pub struct HelperProcess {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<Result<ConsoleSnapshot, ReceiveError>>,
}

impl HelperProcess {
    pub fn spawn(mut cmd: Command) -> io::Result<Self> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            child.wait()?;
            return Err(io::Error::other("processo auxiliar sem entrada ou saída"));
        };
        let (tx, replies) = mpsc::channel();
        // termina sozinha quando o processo fecha o stdout ou quando ninguém mais escuta
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(parse_reply(&line)).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, stdin, replies })
    }
}

fn parse_reply(line: &str) -> Result<ConsoleSnapshot, ReceiveError> {
    // só a posição do erro: a mensagem do serde poderia repetir um trecho da tela no log
    serde_json::from_str(line)
        .map_err(|e| ReceiveError::Invalid(format!("resposta inválida do leitor (coluna {})", e.column())))
}

impl Helper for HelperProcess {
    fn send(&mut self, request: &Request) -> io::Result<()> {
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        self.stdin.write_all(&line)?;
        self.stdin.flush()
    }

    fn receive(&mut self, timeout: Duration) -> Result<ConsoleSnapshot, ReceiveError> {
        match self.replies.recv_timeout(timeout) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => Err(ReceiveError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(ReceiveError::Closed),
        }
    }
}

impl Drop for HelperProcess {
    fn drop(&mut self) {
        // `kill` só falha se o processo já saiu; o `wait` o recolhe
        let _ = self.child.kill();
        if let Err(e) = self.child.wait() {
            crate::diag_log(&format!("leitor de terminais não encerrado: {e}"));
        }
    }
}

/// Inicia o próprio executável em modo auxiliar.
pub fn start_helper() -> io::Result<HelperProcess> {
    #[cfg(not(test))]
    let exe = std::env::current_exe()?;
    // o executável dos testes não é o app: quem precisa do auxiliar diz onde há um
    #[cfg(test)]
    let exe = std::env::var_os("CCU_LIVE_APP").ok_or(io::ErrorKind::NotFound)?;
    let mut cmd = Command::new(exe);
    cmd.arg(SNAPSHOT_FLAG);
    HelperProcess::spawn(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    fn snap(pid: u32) -> Result<ConsoleSnapshot, ReceiveError> {
        Ok(ConsoleSnapshot { pid, hwnd: None, title: None, screen: None, typed: None, processes: vec![] })
    }

    /// O que os auxiliares falsos receberam e quantos foram encerrados.
    #[derive(Default)]
    struct Log {
        sent: Vec<Vec<u32>>,
        typed: usize,
        started: usize,
        stopped: usize,
    }

    struct Fake {
        replies: VecDeque<Result<ConsoleSnapshot, ReceiveError>>,
        send_fails: bool,
        log: Rc<RefCell<Log>>,
    }

    impl Helper for Fake {
        fn send(&mut self, request: &Request) -> io::Result<()> {
            if self.send_fails {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            match request {
                Request::Read(pids) => self.log.borrow_mut().sent.push(pids.clone()),
                Request::Type { .. } => self.log.borrow_mut().typed += 1,
            }
            Ok(())
        }
        fn receive(&mut self, _timeout: Duration) -> Result<ConsoleSnapshot, ReceiveError> {
            self.replies.pop_front().unwrap_or(Err(ReceiveError::TimedOut))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.log.borrow_mut().stopped += 1;
        }
    }

    /// Fábrica de auxiliares falsos, um roteiro por processo iniciado.
    struct Fakes {
        queue: VecDeque<Fake>,
        log: Rc<RefCell<Log>>,
    }

    impl Fakes {
        fn new(scripts: Vec<Vec<Result<ConsoleSnapshot, ReceiveError>>>) -> Self {
            let log = Rc::new(RefCell::new(Log::default()));
            let queue = scripts
                .into_iter()
                .map(|replies| Fake { replies: replies.into(), send_fails: false, log: log.clone() })
                .collect();
            Fakes { queue, log }
        }

        fn read(&mut self, reader: &mut ScreenReader<Fake>, pids: &[u32], now: Instant) -> Round {
            reader.read(pids, now, || {
                let fake = self.queue.pop_front().ok_or(io::ErrorKind::NotFound)?;
                self.log.borrow_mut().started += 1;
                Ok(fake)
            })
        }

        fn sent(&self) -> Vec<Vec<u32>> {
            self.log.borrow().sent.clone()
        }

        fn started_and_stopped(&self) -> (usize, usize) {
            (self.log.borrow().started, self.log.borrow().stopped)
        }
    }

    fn pids(round: &Round) -> Vec<u32> {
        round.snapshots.iter().map(|s| s.pid).collect()
    }

    #[test]
    fn one_helper_serves_consecutive_rounds() {
        let mut fakes = Fakes::new(vec![vec![snap(1), snap(2), snap(1), snap(2)]]);
        let mut reader = ScreenReader::default();
        let now = Instant::now();

        for _ in 0..2 {
            let round = fakes.read(&mut reader, &[1, 2], now);
            assert_eq!((pids(&round), round.problem), (vec![1, 2], None));
        }

        assert_eq!(fakes.started_and_stopped(), (1, 0));
        assert_eq!(fakes.sent(), [[1, 2], [1, 2]]);
    }

    #[test]
    fn a_stalled_terminal_does_not_stop_the_others_and_stays_out_for_a_while() {
        let stall = || Err(ReceiveError::TimedOut);
        let mut fakes = Fakes::new(vec![
            vec![snap(1), stall()],
            vec![snap(3), snap(1), snap(3), snap(1), stall()],
            vec![snap(1), snap(1), snap(2), stall()],
        ]);
        let mut reader = ScreenReader::default();
        let now = Instant::now();

        let after = |secs| now + Duration::from_secs(secs);

        let round = fakes.read(&mut reader, &[1, 2, 3], now);
        assert_eq!(pids(&round), [1, 3], "só o que travou fica sem leitura");
        assert!(round.problem.as_deref().is_some_and(|p| p.contains('2')), "{:?}", round.problem);
        assert_eq!(fakes.started_and_stopped(), (2, 1), "o auxiliar travado é encerrado");

        let round = fakes.read(&mut reader, &[1, 2, 3], after(4));
        assert_eq!((pids(&round), round.problem), (vec![1, 3], None));

        // volta logo; travando de novo, fica mais tempo de fora e não repete o aviso no log
        let round = fakes.read(&mut reader, &[1, 2], after(6));
        assert_eq!((pids(&round), round.problem), (vec![1], None));
        assert_eq!(pids(&fakes.read(&mut reader, &[1, 2], after(30))), [1]);

        // respondeu: a próxima falha volta a contar do começo
        assert_eq!(pids(&fakes.read(&mut reader, &[1, 2], after(37))), [1, 2]);
        assert_eq!(fakes.sent(), [vec![1, 2, 3], vec![3], vec![1, 3], vec![1, 2], vec![1], vec![1, 2]]);
        assert!(reader.excluded.is_empty());
    }

    /// Demora de verdade a cada resposta, sem travar.
    struct Slow(Vec<u32>, Duration);

    impl Helper for Slow {
        fn send(&mut self, request: &Request) -> io::Result<()> {
            if let Request::Read(pids) = request {
                self.0 = pids.clone();
            }
            Ok(())
        }
        fn receive(&mut self, timeout: Duration) -> Result<ConsoleSnapshot, ReceiveError> {
            std::thread::sleep(self.1.min(timeout));
            if self.1 > timeout { Err(ReceiveError::TimedOut) } else { snap(self.0.remove(0)) }
        }
    }

    #[test]
    fn a_slow_round_blames_nobody_and_the_next_one_starts_with_who_was_left() {
        let mut reader = ScreenReader::default();
        let read = |reader: &mut ScreenReader<Slow>| reader.read(&[1, 2, 3, 4, 5], Instant::now(), || Ok(Slow(vec![], Duration::from_millis(700))));

        let round = read(&mut reader);
        assert_eq!(pids(&round), [1, 2, 3, 4]);
        assert!(round.problem.is_some() && reader.excluded.is_empty());

        assert_eq!(pids(&read(&mut reader))[0], 5);
    }

    #[test]
    fn several_consoles_closing_in_a_row_do_not_end_the_round() {
        let died = || Err(ReceiveError::Closed);
        let mut fakes = Fakes::new(vec![vec![snap(1), died()], vec![snap(2), died()], vec![snap(3)]]);
        let round = fakes.read(&mut ScreenReader::default(), &[1, 2, 3], Instant::now());
        assert_eq!((pids(&round), round.problem), (vec![1, 2, 3], None));
    }

    #[test]
    fn dead_helper_is_restarted_once_for_the_unanswered_terminals() {
        let mut fakes = Fakes::new(vec![vec![snap(1), Err(ReceiveError::Closed)], vec![snap(2), snap(3), snap(2)]]);
        let mut reader = ScreenReader::default();
        let now = Instant::now();

        let round = fakes.read(&mut reader, &[1, 2, 3], now);
        assert_eq!((pids(&round), round.problem), (vec![1, 2, 3], None));
        assert_eq!(fakes.sent(), [vec![1, 2, 3], vec![2, 3]]);
        assert_eq!(fakes.started_and_stopped(), (2, 1));

        // morrer não é travar: ninguém fica de fora
        assert_eq!(pids(&fakes.read(&mut reader, &[2], now)), [2]);
    }

    #[test]
    fn helper_that_died_while_idle_is_replaced() {
        let mut fakes = Fakes::new(vec![vec![snap(1)], vec![snap(1)]]);
        let mut reader = ScreenReader::default();
        fakes.read(&mut reader, &[1], Instant::now());
        reader.helper.as_mut().unwrap().send_fails = true;

        let round = fakes.read(&mut reader, &[1], Instant::now());

        assert_eq!((pids(&round), round.problem), (vec![1], None));
        assert_eq!(fakes.started_and_stopped(), (2, 1));
    }

    #[test]
    fn gives_up_after_the_second_death_and_tries_again_next_round() {
        let mut fakes = Fakes::new(vec![
            vec![snap(1), Err(ReceiveError::Closed)],
            vec![Err(ReceiveError::Closed)],
            vec![snap(2)],
        ]);
        let mut reader = ScreenReader::default();
        let now = Instant::now();

        let round = fakes.read(&mut reader, &[1, 2], now);
        assert_eq!(pids(&round), [1]);
        assert!(round.problem.is_some());

        assert_eq!(pids(&fakes.read(&mut reader, &[2], now)), [2]);
        assert_eq!(fakes.started_and_stopped(), (3, 2));
    }

    #[test]
    fn unexpected_and_invalid_lines_are_ignored() {
        let script = vec![snap(99), Err(ReceiveError::Invalid("linha 1".into())), snap(1), snap(1), snap(2)];
        let mut fakes = Fakes::new(vec![script]);
        let mut reader = ScreenReader::default();

        let round = fakes.read(&mut reader, &[1, 2], Instant::now());

        assert_eq!(pids(&round), [1, 2]);
        assert_eq!(round.problem.as_deref(), Some("linha 1"));
    }

    #[test]
    fn nothing_is_started_without_terminals_and_a_failed_start_is_reported() {
        let mut fakes = Fakes::new(vec![]);
        let mut reader = ScreenReader::default();

        assert!(fakes.read(&mut reader, &[], Instant::now()).problem.is_none());
        let round = fakes.read(&mut reader, &[1], Instant::now());

        assert!(round.snapshots.is_empty() && round.problem.is_some());
    }

    #[test]
    fn typing_is_never_repeated_after_it_was_sent() {
        let typed = |ok| Ok(ConsoleSnapshot { pid: 1, hwnd: None, title: None, screen: None, typed: Some(ok), processes: vec![] });
        let mut fakes = Fakes::new(vec![vec![snap(1), typed(true), Err(ReceiveError::Closed)], vec![typed(false)]]);
        let mut reader = ScreenReader::default();
        let mut send = |reader: &mut ScreenReader<Fake>| {
            reader.type_keys(1, vec![], || {
                fakes.log.borrow_mut().started += 1;
                fakes.queue.pop_front().ok_or_else(|| io::ErrorKind::NotFound.into())
            })
        };
        assert_eq!(send(&mut reader), Ok(true), "respostas de leituras antigas são puladas");
        assert!(send(&mut reader).is_err());
        assert_eq!(send(&mut reader), Ok(false));
        assert_eq!((fakes.log.borrow().typed, fakes.started_and_stopped()), (3, (2, 1)));
    }

    #[test]
    fn dropping_the_reader_stops_the_helper() {
        let mut fakes = Fakes::new(vec![vec![snap(1)]]);
        let mut reader = ScreenReader::default();
        fakes.read(&mut reader, &[1], Instant::now());

        drop(reader);

        assert_eq!(fakes.started_and_stopped(), (1, 1));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn process_delivers_reply_lines_and_notices_the_exit() {
        let file = std::env::temp_dir().join(format!("claude-usage-helper-{}.txt", std::process::id()));
        std::fs::write(&file, "{\"pid\":7,\"hwnd\":null,\"title\":null,\"screen\":null}\nlixo\n").unwrap();
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "type"]).arg(&file);
        let mut helper = HelperProcess::spawn(cmd).unwrap();
        let wait = Duration::from_secs(10);

        assert_eq!(helper.receive(wait).map(|s| s.pid), Ok(7));
        assert!(matches!(helper.receive(wait), Err(ReceiveError::Invalid(_))));
        assert_eq!(helper.receive(wait), Err(ReceiveError::Closed));
        let _ = std::fs::remove_file(&file);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn process_that_stays_silent_times_out_and_is_killed_on_drop() {
        // `findstr` fica lendo o stdin e não escreve nada: faz o papel de um auxiliar travado
        let mut cmd = Command::new("findstr");
        cmd.arg("zzz");
        let mut helper = HelperProcess::spawn(cmd).unwrap();
        helper.send(&Request::Read(vec![1, 2])).unwrap();
        assert_eq!(helper.receive(Duration::from_millis(300)), Err(ReceiveError::TimedOut));

        let start = Instant::now();
        drop(helper);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
