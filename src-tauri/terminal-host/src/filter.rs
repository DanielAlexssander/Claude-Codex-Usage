//! Separa da saída da CLI as perguntas ao terminal (cor, posição do cursor, modelo…). O host responde
//! por conta própria; se elas chegassem às janelas, cada uma responderia também e as respostas
//! repetidas apareceriam como texto digitado.

/// Sequência maior que isso (ex.: uma cópia grande por OSC 52) segue sem ser examinada.
const MAX_HELD: usize = 64 * 1024;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum State {
    #[default]
    Text,
    Escape,
    Csi,
    /// OSC, DCS, APC, PM e SOS: vão até `BEL` ou `ESC \`
    String,
    StringEscape,
}

#[derive(Default)]
pub struct Filter {
    state: State,
    /// sequência ainda incompleta
    held: Vec<u8>,
    /// a CLI pediu as teclas no formato do Windows (`?9001h`)
    pub win32_input: bool,
}

/// Se uma sequência CSI completa pede uma resposta.
fn is_csi_query(seq: &[u8]) -> bool {
    let body = &seq[2..];
    let Some((&last, params)) = body.split_last() else { return false };
    let first_number = || {
        let digits: Vec<u8> = params.iter().copied().take_while(u8::is_ascii_digit).collect();
        String::from_utf8_lossy(&digits).parse::<u32>().unwrap_or(0)
    };
    match last {
        b'c' | b'n' => true,
        b'p' => params.contains(&b'$'),
        b'q' => params.first() == Some(&b'>'),
        b'u' => params.first() == Some(&b'?'),
        b't' => matches!(first_number(), 11 | 13..=16 | 18..=21),
        b'x' => true,
        _ => false,
    }
}

/// Se uma sequência OSC ou DCS completa pede uma resposta.
fn is_string_query(seq: &[u8]) -> bool {
    match seq.get(1) {
        Some(b']') => {
            let body = &seq[2..];
            let end = body.iter().position(|&b| b == BEL || b == ESC).unwrap_or(body.len());
            let mut parts = body[..end].split(|&b| b == b';');
            let code = parts.next().unwrap_or_default();
            matches!(code, b"4" | b"5" | b"10" | b"11" | b"12" | b"17" | b"19" | b"52") && parts.any(|p| p == b"?")
        }
        Some(b'P') => seq[2..].starts_with(b"+q") || seq[2..].starts_with(b"$q"),
        _ => false,
    }
}

impl Filter {
    /// O que pode ser mostrado. Uma sequência cortada no fim espera o próximo pedaço.
    pub fn pass(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len() + self.held.len());
        for &byte in input {
            self.step(byte, &mut out);
        }
        out
    }

    fn step(&mut self, byte: u8, out: &mut Vec<u8>) {
        if self.state == State::Text {
            if byte == ESC {
                self.held.push(byte);
                self.state = State::Escape;
            } else {
                out.push(byte);
            }
            return;
        }
        // um ESC no meio de uma CSI a cancela e começa outra
        if byte == ESC && matches!(self.state, State::Escape | State::Csi) {
            out.append(&mut self.held);
            self.held.push(byte);
            self.state = State::Escape;
            return;
        }
        self.held.push(byte);
        match self.state {
            State::Escape => match byte {
                b'[' => self.state = State::Csi,
                b']' | b'P' | b'_' | b'^' | b'X' => self.state = State::String,
                // intermediários (ex.: `ESC ( B`): ainda falta o final
                0x20..=0x2f => {}
                _ => self.finish(false, out),
            },
            State::Csi if (0x40..=0x7e).contains(&byte) => {
                self.track_modes();
                self.finish(is_csi_query(&self.held), out);
            }
            State::String if byte == BEL => self.finish(is_string_query(&self.held), out),
            State::String if byte == ESC => self.state = State::StringEscape,
            State::StringEscape if byte == b'\\' => self.finish(is_string_query(&self.held), out),
            State::StringEscape => self.state = State::String,
            _ => {}
        }
        if self.held.len() > MAX_HELD {
            self.finish(false, out);
        }
    }

    fn finish(&mut self, drop: bool, out: &mut Vec<u8>) {
        if !drop {
            out.extend_from_slice(&self.held);
        }
        self.held.clear();
        self.state = State::Text;
    }

    fn track_modes(&mut self) {
        let Some(body) = self.held.strip_prefix(b"\x1b[?") else { return };
        let Some((&last, params)) = body.split_last() else { return };
        if matches!(last, b'h' | b'l') && params.split(|&b| b == b';').any(|p| p == b"9001") {
            self.win32_input = last == b'h';
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(input: &str) -> String {
        String::from_utf8(Filter::default().pass(input.as_bytes())).unwrap()
    }

    #[test]
    fn questions_are_removed_and_the_rest_is_untouched() {
        for query in [
            "\x1b[c", "\x1b[0c", "\x1b[>c", "\x1b[6n", "\x1b[?6n", "\x1b[?2026$p", "\x1b[>0q", "\x1b[?u", "\x1b[18t",
            "\x1b]11;?\x07", "\x1b]10;?\x1b\\", "\x1b]4;1;?\x07", "\x1bP+q544e\x1b\\",
        ] {
            assert_eq!(pass(&format!("a{query}b")), "ab", "{query:?}");
        }
        for kept in [
            "\x1b[1;38;2;1;2;3mação\x1b[0m", "\x1b[2 q", "\x1b[?2004h", "\x1b]0;título?\x07", "\x1b]8;;https://a.b/?x\x1b\\",
            "\x1b(B", "\x1b7\x1b8", "\x1b[8;30;120t", "\x1b[>1u", "\x1b]52;c;YQ==\x07", "\x1b[!p",
        ] {
            assert_eq!(pass(kept), kept, "{kept:?}");
        }
    }

    #[test]
    fn a_sequence_split_between_reads_is_still_recognized() {
        let text = "x\x1b[31my\x1b]11;?\x1b\\z\x1b[6nw";
        for cut in 1..text.len() {
            let mut filter = Filter::default();
            let mut out = filter.pass(&text.as_bytes()[..cut]);
            out.extend(filter.pass(&text.as_bytes()[cut..]));
            assert_eq!(String::from_utf8(out).unwrap(), "x\x1b[31myzw", "corte em {cut}");
        }
    }

    #[test]
    fn a_long_string_is_not_held_forever() {
        let long = format!("\x1b]52;c;{}\x07", "A".repeat(MAX_HELD * 2));
        assert_eq!(pass(&long), long);
    }

    #[test]
    fn remembers_the_windows_key_format() {
        let mut filter = Filter::default();
        filter.pass(b"\x1b[?1004;9001h");
        assert!(filter.win32_input);
        filter.pass(b"\x1b[?9001l");
        assert!(!filter.win32_input);
    }
}
