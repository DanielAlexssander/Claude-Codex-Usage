//! Teclas que o usuário digita na janela de terminais, no formato dos eventos do console.
//!
//! A interface manda texto, colagens e teclas especiais; aqui viram pares "apertou/soltou". Só a
//! tradução: quem escreve no console é o processo auxiliar (ver `console`).

use serde::{Deserialize, Serialize};

/// Máximo de caracteres de um envio (uma colagem grande cabe; acima disso é recusado).
pub const MAX_CHARS: usize = 100_000;

// dwControlKeyState
const SHIFT: u32 = 0x0010;
const LEFT_CTRL: u32 = 0x0008;
const LEFT_ALT: u32 = 0x0002;
const ENHANCED: u32 = 0x0100;

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum KeyInput {
    /// caracteres digitados
    Text { text: String },
    /// `bracketed`: entre as marcas de colagem, para o programa não tratar cada linha como Enter
    Paste { paste: String, #[serde(default)] bracketed: bool },
    /// tecla especial ou combinação, com o nome de `KeyboardEvent.key`
    Press {
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        shift: bool,
    },
}

/// Uma tecla do console: código virtual, unidade UTF-16 e modificadores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub vk: u16,
    pub unit: u16,
    pub state: u32,
}

/// `Err` se o pedido passa do limite ou tem uma tecla que o app não conhece.
pub fn check(keys: &[KeyInput]) -> Result<(), String> {
    let size: usize = keys
        .iter()
        .map(|key| match key {
            KeyInput::Text { text } | KeyInput::Paste { paste: text, .. } => text.len(),
            KeyInput::Press { .. } => 1,
        })
        .sum();
    if size > MAX_CHARS {
        return Err("O texto é grande demais para enviar ao terminal de uma vez.".into());
    }
    let unknown = keys.iter().find_map(|key| match key {
        KeyInput::Press { key: name, ctrl, alt, shift } if press(name, *ctrl, *alt, *shift).is_none() => Some(name),
        _ => None,
    });
    unknown.map_or(Ok(()), |name| Err(format!("Tecla desconhecida: {name}")))
}

pub fn strokes(keys: &[KeyInput]) -> Vec<Stroke> {
    keys.iter()
        .flat_map(|key| match key {
            KeyInput::Text { text } => typed(text),
            KeyInput::Paste { paste, bracketed } => pasted(paste, *bracketed),
            KeyInput::Press { key, ctrl, alt, shift } => press(key, *ctrl, *alt, *shift).into_iter().collect(),
        })
        .collect()
}

/// Quebra de linha vira Enter; os outros caracteres de controle ficam de fora (um ESC no meio do
/// texto viraria um comando).
fn typed(text: &str) -> Vec<Stroke> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    text.encode_utf16().filter_map(character).collect()
}

fn pasted(text: &str, bracketed: bool) -> Vec<Stroke> {
    if !bracketed {
        return typed(text);
    }
    // o ESC das marcas vai sem código de tecla: é o começo de uma sequência, e não a tecla Esc
    let raw = |mark: &str| mark.bytes().map(|b| Stroke { vk: 0, unit: b.into(), state: 0 }).collect::<Vec<_>>();
    [raw(PASTE_START), typed(text), raw(PASTE_END)].concat()
}

fn character(unit: u16) -> Option<Stroke> {
    let ascii = u8::try_from(unit).ok().filter(u8::is_ascii);
    let (vk, state) = match ascii {
        Some(b'\r') => (0x0D, 0),
        Some(b'\t') => (0x09, 0),
        Some(b' ') => (0x20, 0),
        Some(c) if c.is_ascii_control() => return None,
        Some(c) if c.is_ascii_uppercase() => (c.into(), SHIFT),
        Some(c) if c.is_ascii_alphanumeric() => (c.to_ascii_uppercase().into(), 0),
        // símbolos e acentos dependem do teclado: vão só com o caractere
        _ => (0, 0),
    };
    Some(Stroke { vk, unit, state })
}

fn press(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<Stroke> {
    let modifiers = [(ctrl, LEFT_CTRL), (alt, LEFT_ALT), (shift, SHIFT)];
    let state = modifiers.iter().filter(|(on, _)| *on).fold(0, |all, (_, flag)| all | flag);
    let (vk, unit, extra) = match key {
        "Enter" => (0x0D, if ctrl { 0x0A } else { 0x0D }, 0),
        "Backspace" => (0x08, if ctrl { 0x7F } else { 0x08 }, 0),
        "Tab" => (0x09, 0x09, 0),
        "Escape" => (0x1B, 0x1B, 0),
        "PageUp" => (0x21, 0, ENHANCED),
        "PageDown" => (0x22, 0, ENHANCED),
        "End" => (0x23, 0, ENHANCED),
        "Home" => (0x24, 0, ENHANCED),
        "ArrowLeft" => (0x25, 0, ENHANCED),
        "ArrowUp" => (0x26, 0, ENHANCED),
        "ArrowRight" => (0x27, 0, ENHANCED),
        "ArrowDown" => (0x28, 0, ENHANCED),
        "Insert" => (0x2D, 0, ENHANCED),
        "Delete" => (0x2E, 0, ENHANCED),
        _ => return function_key(key).map(|vk| Stroke { vk, unit: 0, state }).or_else(|| combination(key, ctrl, alt, state)),
    };
    Some(Stroke { vk, unit, state: state | extra })
}

fn function_key(key: &str) -> Option<u16> {
    let number: u16 = key.strip_prefix('F')?.parse().ok()?;
    (1..=12).contains(&number).then(|| 0x70 + number - 1)
}

/// Letra, número ou símbolo com Ctrl ou Alt.
fn combination(key: &str, ctrl: bool, alt: bool, state: u32) -> Option<Stroke> {
    let mut chars = key.chars();
    let (c, None) = (chars.next()?, chars.next()) else { return None };
    if !(ctrl || alt) || !(c.is_ascii_graphic() || c == ' ') {
        return None;
    }
    let c = c as u8;
    let vk = if c.is_ascii_alphanumeric() || c == b' ' { c.to_ascii_uppercase().into() } else { 0 };
    // Ctrl+letra é o caractere de controle (Ctrl+C = 3)
    let unit = match c {
        _ if !ctrl => c,
        b' ' => 0,
        c if c.is_ascii_alphabetic() || matches!(c, b'[' | b'\\' | b']' | b'^' | b'_') => c & 0x1F,
        c => c,
    };
    Some(Stroke { vk, unit: unit.into(), state })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str, ctrl: bool, alt: bool, shift: bool) -> KeyInput {
        KeyInput::Press { key: name.into(), ctrl, alt, shift }
    }

    fn text_of(strokes: &[Stroke]) -> String {
        String::from_utf16(&strokes.iter().map(|s| s.unit).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn reads_the_three_kinds_from_the_interface() {
        let json = r#"[{"text":"olá"},{"paste":"a\nb","bracketed":true},{"key":"c","ctrl":true}]"#;
        let keys: Vec<KeyInput> = serde_json::from_str(json).unwrap();
        assert_eq!(
            keys,
            [
                KeyInput::Text { text: "olá".into() },
                KeyInput::Paste { paste: "a\nb".into(), bracketed: true },
                key("c", true, false, false)
            ]
        );
    }

    #[test]
    fn typed_text_keeps_accents_emoji_and_case() {
        let got = strokes(&[KeyInput::Text { text: "Aé 1🚀".into() }]);
        assert_eq!(text_of(&got), "Aé 1🚀");
        assert_eq!(got[0], Stroke { vk: b'A'.into(), unit: b'A'.into(), state: SHIFT });
        assert_eq!(got[1].vk, 0);
        assert_eq!(got[3], Stroke { vk: b'1'.into(), unit: b'1'.into(), state: 0 });
    }

    #[test]
    fn pasted_text_cannot_carry_escape_sequences() {
        let paste = KeyInput::Paste { paste: "um\r\ndois\n\u{1b}[201~três".into(), bracketed: true };
        assert_eq!(text_of(&strokes(&[paste])), "\u{1b}[200~um\rdois\r[201~três\u{1b}[201~");
        let plain = KeyInput::Paste { paste: "a\nb".into(), bracketed: false };
        assert_eq!(text_of(&strokes(&[plain])), "a\rb");
    }

    #[test]
    fn special_keys_and_combinations() {
        let one = |k| strokes(&[k])[0];
        assert_eq!(one(key("Enter", false, false, false)), Stroke { vk: 0x0D, unit: 0x0D, state: 0 });
        assert_eq!(one(key("ArrowUp", false, false, false)), Stroke { vk: 0x26, unit: 0, state: ENHANCED });
        assert_eq!(one(key("c", true, false, false)), Stroke { vk: b'C'.into(), unit: 3, state: LEFT_CTRL });
        assert_eq!(one(key("v", false, true, false)), Stroke { vk: b'V'.into(), unit: b'v'.into(), state: LEFT_ALT });
        assert_eq!(one(key("Tab", false, false, true)), Stroke { vk: 9, unit: 9, state: SHIFT });
        assert_eq!(one(key("F12", false, false, false)).vk, 0x7B);
    }

    #[test]
    fn refuses_unknown_keys_and_huge_texts() {
        assert!(check(&[key("Enter", false, false, false), key("b", true, false, false)]).is_ok());
        for bad in ["AudioVolumeUp", "F13", "", "x"] {
            assert!(check(&[key(bad, false, false, false)]).is_err(), "{bad}");
        }
        assert!(check(&[KeyInput::Text { text: "x".repeat(MAX_CHARS + 1) }]).is_err());
    }
}
