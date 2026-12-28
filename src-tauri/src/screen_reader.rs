//! Lado do app na leitura das telas: mantém um único processo auxiliar (ver `console`), pede os
//! terminais de cada rodada e lida com o que dá errado. Com o PC ocupado uma resposta pode demorar:
//! ela é aproveitada na rodada em que chegar. Só um silêncio longo conta como um console travado,
//! que fica de fora por um tempo em vez de apagar todos os outros.

use crate::console::{ConsoleSnapshot, Request, MAX_PIDS, SNAPSHOT_FLAG};
use crate::console_input::KeyInput;
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Quanto tempo um terminal que travou a leitura fica de fora.
const EXCLUSION: Duration = Duration::from_secs(30);

struct Limits {
    /// quanto uma rodada espera; o que faltar chega numa das próximas
    round: Duration,
    /// silêncio que mostra que um terminal travou o auxiliar. Uma leitura normal leva milissegundos, e com
    /// o processador todo ocupado passa de um segundo: reiniciar o auxiliar nessa hora só piora
    hang: Duration,
}

const LIMITS: Limits = Limits { round: Duration::from_secs(3), hang: Duration::from_secs(10) };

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

/// Um auxiliar e o que ele ainda deve.
struct Session<H> {
    helper: H,
    /// pedidos sem resposta, na ordem em que ele responde
    asked: VecDeque<u32>,
    /// desde quando se espera a próxima resposta
    since: Instant,
}

impl<H: Helper> Session<H> {
    /// Pede os terminais que ainda não foram pedidos.
    fn ask(&mut self, pids: &[u32]) -> io::Result<()> {
        let new: Vec<u32> = pids.iter().copied().filter(|pid| !self.asked.contains(pid)).collect();
        if new.is_empty() {
            return Ok(());
        }
        if self.asked.is_empty() {
            self.since = Instant::now();
        }
        self.asked.extend(&new);
        self.helper.send(&Request::Read(new))
    }

    fn receive(&mut self, timeout: Duration) -> Result<ConsoleSnapshot, ReceiveError> {
        let snapshot = self.helper.receive(timeout)?;
        self.since = Instant::now();
        if let Some(i) = self.asked.iter().position(|&pid| pid == snapshot.pid) {
            self.asked.remove(i);
        }
        Ok(snapshot)
    }
}

pub struct ScreenReader<H> {
    session: Option<Session<H>>,
    /// terminais que travaram a leitura e até quando ficam de fora
    excluded: HashMap<u32, Instant>,
    limits: Limits,
}

impl<H> Default for ScreenReader<H> {
    fn default() -> Self {
        Self { session: None, excluded: HashMap::new(), limits: LIMITS }
    }
}

/// Por que uma rodada não leu todos.
enum Interrupted {
    /// a rodada acabou; as respostas ainda vêm
    Late,
    /// o auxiliar está preso neste terminal
    Stalled(u32),
    Died(String),
}

impl<H: Helper> ScreenReader<H> {
    /// Lê os terminais `pids`, iniciando o auxiliar se preciso. O que não for respondido a tempo fica de
    /// fora do resultado, e a resposta entra na próxima rodada que pedir o terminal.
    pub fn read(&mut self, pids: &[u32], now: Instant, mut start: impl FnMut() -> io::Result<H>) -> Round {
        let mut pending: Vec<u32> = pids.iter().copied().filter(|&pid| !self.is_excluded(pid, now)).take(MAX_PIDS).collect();
        let mut round = Round::default();
        let deadline = Instant::now() + self.limits.round;
        // quantos faltavam quando o auxiliar morreu pela última vez
        let mut left_at_death = None;
        while !pending.is_empty() {
            match self.exchange(&mut pending, &mut round, deadline, &mut start) {
                Ok(()) | Err(Interrupted::Late) => break,
                Err(Interrupted::Stalled(pid)) => {
                    self.session = None;
                    pending.retain(|&p| p != pid);
                    self.exclude(pid, now, &mut round);
                }
                Err(Interrupted::Died(why)) => {
                    // morre quando o console a que estava acoplado fecha: tenta de novo, enquanto avançar
                    self.session = None;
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
        let sent = self.session.as_mut().is_some_and(|session| session.helper.send(&request).is_ok());
        if !sent {
            self.session = None;
            let session = self.started(&mut start).map_err(|e| format!("não foi possível iniciar o leitor: {e}"))?;
            session.helper.send(&request).map_err(|e| format!("leitor encerrado: {e}"))?;
        }
        let deadline = Instant::now() + self.limits.hang;
        let Some(session) = self.session.as_mut() else { return Ok(false) };
        loop {
            match session.receive(deadline.saturating_duration_since(Instant::now())) {
                Ok(ConsoleSnapshot { pid: from, typed: Some(typed), .. }) if from == pid => return Ok(typed),
                Ok(_) | Err(ReceiveError::Invalid(_)) => {}
                Err(e) => {
                    self.session = None;
                    return Err(format!("sem resposta do terminal {pid}: {e:?}"));
                }
            }
        }
    }

    /// O auxiliar em execução, iniciado agora se não há um.
    fn started(&mut self, start: &mut impl FnMut() -> io::Result<H>) -> io::Result<&mut Session<H>> {
        let session = match self.session.take() {
            Some(session) => session,
            None => Session { helper: start()?, asked: VecDeque::new(), since: Instant::now() },
        };
        Ok(self.session.insert(session))
    }

    /// Pede os pendentes e recolhe as respostas até acabar, dar a hora, travar ou o auxiliar morrer.
    fn exchange(
        &mut self,
        pending: &mut Vec<u32>,
        round: &mut Round,
        deadline: Instant,
        start: &mut impl FnMut() -> io::Result<H>,
    ) -> Result<(), Interrupted> {
        let hang = self.limits.hang;
        let session =
            self.started(start).map_err(|e| Interrupted::Died(format!("não foi possível iniciar o leitor: {e}")))?;
        session.ask(pending).map_err(|e| Interrupted::Died(format!("leitor encerrado: {e}")))?;
        while !pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            let patience = hang.saturating_sub(session.since.elapsed());
            match session.receive(left.min(patience)) {
                Ok(snapshot) => {
                    // quem não foi pedido nesta rodada é ignorado
                    if let Some(i) = pending.iter().position(|&pid| pid == snapshot.pid) {
                        pending.remove(i);
                        round.snapshots.push(snapshot);
                    }
                }
                Err(ReceiveError::Invalid(why)) => round.problem = Some(why),
                Err(ReceiveError::TimedOut) => {
                    return Err(match session.asked.front() {
                        Some(&pid) if patience <= left => Interrupted::Stalled(pid),
                        _ => Interrupted::Late,
                    });
                }
                Err(ReceiveError::Closed) => return Err(Interrupted::Died("o leitor encerrou sozinho".into())),
            }
        }
        Ok(())
    }

    fn is_excluded(&self, pid: u32, now: Instant) -> bool {
        self.excluded.get(&pid).is_some_and(|&until| now < until)
    }

    fn exclude(&mut self, pid: u32, now: Instant, round: &mut Round) {
        // quem volta a responder sai da lista: avisa só na primeira vez, para não encher o log
        if self.excluded.insert(pid, now + EXCLUSION).is_none() {
            let secs = EXCLUSION.as_secs();
            round.problem = Some(format!("o terminal do processo {pid} não respondeu; fica de fora por {secs} s"));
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

    const STALL: Result<ConsoleSnapshot, ReceiveError> = Err(ReceiveError::TimedOut);

    #[test]
    fn a_late_answer_is_used_in_the_next_round_without_restarting_the_helper() {
        let mut fakes = Fakes::new(vec![vec![snap(1), STALL, snap(2), snap(3), snap(1), snap(1), snap(2), snap(3)]]);
        let mut reader = ScreenReader::default();
        let now = Instant::now();

        let round = fakes.read(&mut reader, &[1, 2, 3], now);
        assert_eq!((pids(&round), round.problem), (vec![1], None), "demorar não é problema de ninguém");

        assert_eq!(pids(&fakes.read(&mut reader, &[1, 2, 3], now)), [2, 3, 1]);
        assert_eq!(pids(&fakes.read(&mut reader, &[1, 2, 3], now)), [1, 2, 3]);

        assert_eq!(fakes.sent(), [vec![1, 2, 3], vec![1], vec![1, 2, 3]], "quem já foi pedido não é pedido de novo");
        assert_eq!(fakes.started_and_stopped(), (1, 0));
        assert!(reader.excluded.is_empty());
    }

    #[test]
    fn a_stalled_terminal_does_not_stop_the_others_and_stays_out_for_a_while() {
        let mut fakes = Fakes::new(vec![
            vec![snap(1), STALL],
            vec![snap(3), snap(1), snap(3), snap(1), STALL],
            vec![snap(1), snap(2)],
        ]);
        // sem paciência: qualquer silêncio já é um travamento
        let limits = Limits { hang: Duration::ZERO, ..LIMITS };
        let mut reader = ScreenReader { limits, ..ScreenReader::default() };
        let now = Instant::now();
        let after = |secs| now + Duration::from_secs(secs);

        let round = fakes.read(&mut reader, &[1, 2, 3], now);
        assert_eq!(pids(&round), [1, 3], "só o que travou fica sem leitura");
        assert!(round.problem.as_deref().is_some_and(|p| p.contains('2')), "{:?}", round.problem);
        assert_eq!(fakes.started_and_stopped(), (2, 1), "o auxiliar travado é encerrado");

        let round = fakes.read(&mut reader, &[1, 2, 3], after(29));
        assert_eq!((pids(&round), round.problem), (vec![1, 3], None));

        // passado o prazo ele volta a ser pedido; travando de novo, não repete o aviso no log
        let round = fakes.read(&mut reader, &[1, 2], after(31));
        assert_eq!((pids(&round), round.problem), (vec![1], None));

        assert_eq!(pids(&fakes.read(&mut reader, &[1, 2], after(62))), [1, 2]);
        assert!(reader.excluded.is_empty(), "voltou a responder");
        assert_eq!(fakes.sent(), [vec![1, 2, 3], vec![3], vec![1, 3], vec![1, 2], vec![1, 2]]);
    }

    /// Lê por um minuto os terminais de `CCU_LIVE_PIDS` com o app de `CCU_LIVE_APP`, de preferência com o PC
    /// ocupado. Não mostra o conteúdo das telas.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "lê terminais abertos"]
    fn live_busy_pc_does_not_restart_the_helper() {
        let list: Vec<u32> = std::env::var("CCU_LIVE_PIDS").unwrap().split(',').map(|p| p.parse().unwrap()).collect();
        let (mut reader, mut last) = (ScreenReader::default(), crate::sessions::last_reads::LastReads::default());
        let (mut started, mut rounds, mut late, mut blank, mut slowest) = (0, 0, 0, 0, Duration::ZERO);
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(60) {
            let now = Instant::now();
            let round = reader.read(&list, now, || {
                started += 1;
                start_helper()
            });
            slowest = slowest.max(now.elapsed());
            rounds += 1;
            late += usize::from(round.snapshots.len() < list.len());
            let shown = last.fill(&list, round.snapshots, now);
            blank += list.len() - shown.iter().filter(|s| s.screen.is_some()).count();
            if let Some(problem) = round.problem {
                println!("{problem}");
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        println!("{rounds} rodadas, {late} incompletas, a mais lenta em {slowest:?}; {started} leitores; {blank} cartões sem tela");
        assert_eq!((started, blank), (1, 0));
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
        reader.session.as_mut().unwrap().helper.send_fails = true;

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
