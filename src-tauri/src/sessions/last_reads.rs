//! A última tela boa de cada terminal. Uma leitura pode falhar por um instante (o console está abrindo ou
//! fechando, o PC está ocupado): enquanto isso vale a anterior, em vez de o cartão ficar sem tela.

use crate::console::ConsoleSnapshot;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Por quanto tempo a tela anterior vale. Passa do maior intervalo sem ler um terminal que travou
/// (ver `screen_reader`): só some a tela de quem falha várias vezes seguidas.
const GRACE: Duration = Duration::from_secs(45);

#[derive(Default)]
pub struct LastReads(HashMap<u32, (ConsoleSnapshot, Instant)>);

impl LastReads {
    /// As leituras da rodada, com a anterior no lugar das que falharam. Esquece quem não está em `pids`.
    pub fn fill(&mut self, pids: &[u32], snapshots: Vec<ConsoleSnapshot>, now: Instant) -> Vec<ConsoleSnapshot> {
        let mut read: HashMap<u32, ConsoleSnapshot> = snapshots.into_iter().map(|s| (s.pid, s)).collect();
        let mut last = std::mem::take(&mut self.0);
        let mut result = Vec::with_capacity(pids.len());
        for &pid in pids {
            let current = read.remove(&pid);
            let kept = match current {
                Some(good) if good.screen.is_some() => Some((good, now)),
                failed => match last.remove(&pid).filter(|(_, at)| now.duration_since(*at) < GRACE) {
                    Some(previous) => Some(previous),
                    None => {
                        result.extend(failed);
                        None
                    }
                },
            };
            if let Some((snapshot, at)) = kept {
                result.push(snapshot.clone());
                self.0.insert(pid, (snapshot, at));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::TerminalScreen;

    fn read(pid: u32, text: &str) -> ConsoleSnapshot {
        let screen = TerminalScreen { cols: 80, rows: 30, cursor: None, lines: vec![vec![(text.into(), -1, -1)]] };
        ConsoleSnapshot { screen: Some(screen), ..failed(pid) }
    }

    fn failed(pid: u32) -> ConsoleSnapshot {
        ConsoleSnapshot { pid, hwnd: None, title: None, screen: None, typed: None, processes: vec![] }
    }

    #[test]
    fn a_failed_read_keeps_the_previous_screen_for_a_while() {
        let (mut last, start) = (LastReads::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        assert_eq!(last.fill(&[1, 2], vec![read(1, "a"), read(2, "b")], start), [read(1, "a"), read(2, "b")]);
        // sem resposta e resposta sem tela dão no mesmo
        assert_eq!(last.fill(&[1, 2], vec![failed(2)], at(1)), [read(1, "a"), read(2, "b")]);
        assert_eq!(last.fill(&[1, 2], vec![read(1, "c")], at(40)), [read(1, "c"), read(2, "b")]);
        assert_eq!(last.fill(&[1, 2], vec![failed(2)], at(50)), [read(1, "c"), failed(2)], "o prazo não se renova sozinho");
    }

    #[test]
    fn a_closed_terminal_is_forgotten_and_a_new_one_has_nothing_to_show() {
        let (mut last, now) = (LastReads::default(), Instant::now());
        last.fill(&[1], vec![read(1, "a")], now);
        assert!(last.fill(&[], vec![], now).is_empty());
        assert!(last.fill(&[1], vec![], now).is_empty());
    }
}
