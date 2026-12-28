//! A última tela boa de cada terminal. Uma leitura pode falhar por um instante (o console está abrindo ou
//! fechando) ou demorar (o PC está ocupado): enquanto isso vale a anterior, em vez de o cartão ficar sem tela.

use crate::console::ConsoleSnapshot;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Por quanto tempo a tela anterior vale quando o terminal responde que não tem tela.
const REFUSED: Duration = Duration::from_secs(45);
/// E quando ele não responde: a demora é do PC, não do terminal.
const SILENT: Duration = Duration::from_secs(5 * 60);

struct Last {
    snapshot: ConsoleSnapshot,
    read_at: Instant,
    /// desde quando ele responde sem tela
    refusing: Option<Instant>,
}

impl Last {
    fn is_valid(&self, now: Instant) -> bool {
        self.refusing.is_none_or(|since| now.duration_since(since) < REFUSED) && now.duration_since(self.read_at) < SILENT
    }
}

#[derive(Default)]
pub struct LastReads(HashMap<u32, Last>);

impl LastReads {
    /// As leituras da rodada, com a anterior no lugar das que faltam. Esquece quem não está em `pids`.
    pub fn fill(&mut self, pids: &[u32], snapshots: Vec<ConsoleSnapshot>, now: Instant) -> Vec<ConsoleSnapshot> {
        let mut read: HashMap<u32, ConsoleSnapshot> = snapshots.into_iter().map(|s| (s.pid, s)).collect();
        let mut previous = std::mem::take(&mut self.0);
        let mut result = Vec::with_capacity(pids.len());
        for &pid in pids {
            let current = read.remove(&pid);
            let last = previous.remove(&pid);
            let kept = match &current {
                Some(good) if good.screen.is_some() => Some(Last { snapshot: good.clone(), read_at: now, refusing: None }),
                Some(_) => last.map(|l| Last { refusing: l.refusing.or(Some(now)), ..l }),
                None => last,
            };
            match kept.filter(|l| l.is_valid(now)) {
                Some(last) => {
                    result.push(last.snapshot.clone());
                    self.0.insert(pid, last);
                }
                None => result.extend(current),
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
    fn a_terminal_without_a_screen_keeps_the_previous_one_for_a_while() {
        let (mut last, start) = (LastReads::default(), Instant::now());
        let at = |secs| start + Duration::from_secs(secs);
        assert_eq!(last.fill(&[1, 2], vec![read(1, "a"), read(2, "b")], start), [read(1, "a"), read(2, "b")]);
        assert_eq!(last.fill(&[1, 2], vec![read(1, "c"), failed(2)], at(60)), [read(1, "c"), read(2, "b")]);
        assert_eq!(last.fill(&[1, 2], vec![failed(2)], at(104)), [read(1, "c"), read(2, "b")]);
        assert_eq!(last.fill(&[1, 2], vec![failed(2)], at(106)), [read(1, "c"), failed(2)], "o prazo não se renova sozinho");
        assert_eq!(last.fill(&[2], vec![read(2, "d")], at(107)), [read(2, "d")]);
    }

    #[test]
    fn a_late_answer_does_not_clear_the_card() {
        let (mut last, start) = (LastReads::default(), Instant::now());
        last.fill(&[1], vec![read(1, "a")], start);
        assert_eq!(last.fill(&[1], vec![], start + Duration::from_secs(200)), [read(1, "a")]);
        assert!(last.fill(&[1], vec![], start + Duration::from_secs(301)).is_empty());
    }

    #[test]
    fn a_closed_terminal_is_forgotten_and_a_new_one_has_nothing_to_show() {
        let (mut last, now) = (LastReads::default(), Instant::now());
        last.fill(&[1], vec![read(1, "a")], now);
        assert!(last.fill(&[], vec![], now).is_empty());
        assert!(last.fill(&[1], vec![], now).is_empty());
    }
}
