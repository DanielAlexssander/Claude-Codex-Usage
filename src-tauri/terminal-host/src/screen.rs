//! O terminal como o host o vê: acompanha a saída da CLI, responde às perguntas dela e reproduz a tela
//! com o histórico para quem passa a mostrar o terminal no meio do caminho.

use crate::protocol::Size;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};
use std::fmt::Write;
use std::sync::{Arc, Mutex};

/// Linhas que saíram da tela e continuam ao alcance da rolagem.
const HISTORY: usize = 10_000;
/// Cores informadas à CLI que perguntar: o fundo do terminal do app é escuro.
const FOREGROUND: Rgb = Rgb { r: 0xe6, g: 0xe4, b: 0xdf };
const BACKGROUND: Rgb = Rgb { r: 0x0f, g: 0x10, b: 0x0e };
/// Célula, em pixels, para quem pergunta o tamanho da área de texto.
const CELL: (u16, u16) = (8, 17);

struct Dims(Size);

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        self.0.rows.into()
    }
    fn columns(&self) -> usize {
        self.0.cols.into()
    }
}

#[derive(Default)]
struct Notes {
    replies: Vec<u8>,
    title: Option<String>,
    size: Option<Size>,
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Notes>>);

impl Listener {
    fn with<T>(&self, change: impl FnOnce(&mut Notes) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        self.with(|notes| match event {
            Event::PtyWrite(text) => notes.replies.extend(text.into_bytes()),
            Event::ColorRequest(index, format) => {
                let color = if index == NamedColor::Background as usize { BACKGROUND } else { FOREGROUND };
                notes.replies.extend(format(color).into_bytes());
            }
            Event::TextAreaSizeRequest(format) => {
                let size = notes.size.unwrap_or(Size { cols: 80, rows: 24 });
                let window =
                    WindowSize { num_lines: size.rows, num_cols: size.cols, cell_width: CELL.0, cell_height: CELL.1 };
                notes.replies.extend(format(window).into_bytes());
            }
            Event::Title(title) => notes.title = Some(title),
            Event::ResetTitle => notes.title = None,
            _ => {}
        });
    }
}

pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    size: Size,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        let listener = Listener::default();
        listener.with(|n| n.size = Some(size));
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        Screen { term: Term::new(config, &Dims(size), listener.clone()), parser: Processor::new(), listener, size }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Acompanha a saída da CLI e devolve o que responder a ela.
    pub fn feed(&mut self, output: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, output);
        self.listener.with(|n| std::mem::take(&mut n.replies))
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.listener.with(|n| n.size = Some(size));
        self.term.resize(Dims(size));
    }

    pub fn in_alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Sequências que redesenham a tela, o histórico e os modos num terminal limpo do mesmo tamanho.
    pub fn snapshot(&mut self) -> Vec<u8> {
        // uma atualização anunciada (`?2026h`) que ainda não terminou estaria retida
        self.parser.stop_sync(&mut self.term);
        let mut out = String::with_capacity(16 * 1024);
        if self.in_alternate() {
            out.push_str("\x1b[?1049h\x1b[H");
        }
        self.write_lines(&mut out);
        self.write_state(&mut out);
        out.into_bytes()
    }

    fn write_lines(&self, out: &mut String) {
        let grid = self.term.grid();
        let lines: Vec<Line> = (-(grid.history_size() as i32)..self.size.rows as i32).map(Line).collect();
        let last_column = Column(self.size.cols as usize - 1);
        let mut pen = Pen::default();
        for (i, &line) in lines.iter().enumerate() {
            let row = &grid[line];
            let next_has_text = lines.get(i + 1).is_some_and(|&next| used_columns(&grid[next], self.size.cols) > 0);
            // linha que continua na de baixo: sem quebra, quem redesenha pode refluir o texto
            let wraps = row[last_column].flags.contains(Flags::WRAPLINE) && next_has_text;
            let used = if wraps { self.size.cols as usize } else { used_columns(row, self.size.cols) };
            for column in 0..used {
                pen.write_cell(&row[Column(column)], out);
            }
            if !wraps && i + 1 < lines.len() {
                // o fundo da linha não pode vazar para a de baixo
                pen.reset(out);
                out.push_str("\r\n");
            }
        }
        pen.reset(out);
    }

    fn write_state(&self, out: &mut String) {
        let (mode, cursor) = (*self.term.mode(), &self.term.grid().cursor);
        // escrever numa String não falha
        let _ = write!(out, "\x1b[{};{}H", cursor.point.line.0 + 1, cursor.point.column.0 + 1);
        Pen::default().switch(&cursor.template, out);
        for (flag, on) in [
            (TermMode::APP_CURSOR, "\x1b[?1h"),
            (TermMode::APP_KEYPAD, "\x1b="),
            (TermMode::BRACKETED_PASTE, "\x1b[?2004h"),
            (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h"),
            (TermMode::MOUSE_DRAG, "\x1b[?1002h"),
            (TermMode::MOUSE_MOTION, "\x1b[?1003h"),
            (TermMode::UTF8_MOUSE, "\x1b[?1005h"),
            (TermMode::SGR_MOUSE, "\x1b[?1006h"),
            (TermMode::FOCUS_IN_OUT, "\x1b[?1004h"),
        ] {
            if mode.contains(flag) {
                out.push_str(on);
            }
        }
        out.push_str(if mode.contains(TermMode::SHOW_CURSOR) { "\x1b[?25h" } else { "\x1b[?25l" });
        let style = self.term.cursor_style();
        let shape = match style.shape {
            CursorShape::Underline => 4,
            CursorShape::Beam => 6,
            _ => 2,
        };
        let _ = write!(out, "\x1b[{} q", shape - u8::from(style.blinking));
        if let Some(title) = self.listener.with(|n| n.title.clone()) {
            let clean: String = title.chars().filter(|c| !c.is_control()).collect();
            let _ = write!(out, "\x1b]0;{clean}\x07");
        }
    }
}

fn is_blank(cell: &Cell) -> bool {
    let default_background = cell.bg == Color::Named(NamedColor::Background);
    let plain = !cell.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
    matches!(cell.c, ' ' | '\t' | '\0') && default_background && plain && cell.zerowidth().is_none()
}

fn used_columns(row: &alacritty_terminal::grid::Row<Cell>, cols: u16) -> usize {
    (0..cols as usize).rev().find(|&c| !is_blank(&row[Column(c)])).map_or(0, |c| c + 1)
}

/// Aparência atual do texto escrito, para só emitir o que muda.
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    link: Option<String>,
}

const STYLES: Flags = Flags::INVERSE
    .union(Flags::BOLD)
    .union(Flags::ITALIC)
    .union(Flags::DIM)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT)
    .union(Flags::ALL_UNDERLINES);

impl Default for Pen {
    fn default() -> Self {
        let (fg, bg) = (Color::Named(NamedColor::Foreground), Color::Named(NamedColor::Background));
        Pen { fg, bg, flags: Flags::empty(), link: None }
    }
}

impl Pen {
    fn write_cell(&mut self, cell: &Cell, out: &mut String) {
        // a segunda metade de um caractere largo e o espaço deixado antes dele não são texto
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            return;
        }
        self.switch(cell, out);
        out.push(if cell.c.is_control() { ' ' } else { cell.c });
        cell.zerowidth().into_iter().flatten().for_each(|&c| out.push(c));
    }

    fn switch(&mut self, cell: &Cell, out: &mut String) {
        let flags = cell.flags & STYLES;
        if (self.fg, self.bg, self.flags) != (cell.fg, cell.bg, flags) {
            (self.fg, self.bg, self.flags) = (cell.fg, cell.bg, flags);
            out.push_str("\x1b[0");
            self.write_style(out);
            out.push('m');
        }
        let link = cell.hyperlink().map(|l| l.uri().to_string());
        if link != self.link {
            let _ = write!(out, "\x1b]8;;{}\x1b\\", link.as_deref().unwrap_or_default());
            self.link = link;
        }
    }

    fn write_style(&self, out: &mut String) {
        for (flag, code) in [
            (Flags::BOLD, ";1"),
            (Flags::DIM, ";2"),
            (Flags::ITALIC, ";3"),
            (Flags::UNDERLINE, ";4"),
            (Flags::DOUBLE_UNDERLINE, ";4:2"),
            (Flags::UNDERCURL, ";4:3"),
            (Flags::DOTTED_UNDERLINE, ";4:4"),
            (Flags::DASHED_UNDERLINE, ";4:5"),
            (Flags::INVERSE, ";7"),
            (Flags::HIDDEN, ";8"),
            (Flags::STRIKEOUT, ";9"),
        ] {
            if self.flags.contains(flag) {
                out.push_str(code);
            }
        }
        write_color(self.fg, 30, out);
        write_color(self.bg, 40, out);
    }

    fn reset(&mut self, out: &mut String) {
        self.switch(&Cell::default(), out);
    }
}

/// `base`: 30 para o texto, 40 para o fundo.
fn write_color(color: Color, base: usize, out: &mut String) {
    let _ = match color {
        Color::Spec(Rgb { r, g, b }) => write!(out, ";{};2;{r};{g};{b}", base + 8),
        Color::Indexed(n) => write!(out, ";{};5;{n}", base + 8),
        Color::Named(name) => match name as usize {
            n @ 0..=7 => write!(out, ";{}", base + n),
            n @ 8..=15 => write!(out, ";{}", base + 60 + n - 8),
            // a cor padrão já veio com o "0"
            _ => Ok(()),
        },
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { cols: 20, rows: 4 };

    fn screen(text: &str) -> Screen {
        let mut screen = Screen::new(SIZE);
        screen.feed(text.as_bytes());
        screen
    }

    /// Tudo o que se vê (histórico e tela), linha por linha, com as células inteiras.
    fn cells(screen: &Screen) -> Vec<Vec<Cell>> {
        let grid = screen.term.grid();
        (-(grid.history_size() as i32)..screen.size.rows as i32)
            .map(|l| (0..screen.size.cols as usize).map(|c| grid[Line(l)][Column(c)].clone()).collect())
            .collect()
    }

    fn redrawn(original: &mut Screen) -> Screen {
        let mut copy = Screen::new(original.size);
        copy.feed(&original.snapshot());
        copy
    }

    #[test]
    fn a_snapshot_redraws_the_same_terminal() {
        let long = "abcdefghijklmnopqrstuvwxyz 0123456789";
        for text in [
            "olá".to_string(),
            "um\r\ndois\r\n\r\nquatro\r\ncinco\r\nseis\r\n".into(),
            format!("{long}\r\n{long}\r\nfim"),
            "\x1b[1;31mvermelho\x1b[0m \x1b[48;2;10;20;30mfundo\x1b[0m\r\n\x1b[38;5;200;4mx\x1b[0m".into(),
            "日本語 ação 🎉 fim\r\n1234567890123456789日".into(),
            "topo\x1b[4;5Hbaixo\x1b[2;3H".into(),
            "\x1b[44m\x1b[2K\x1b[0m\r\ntexto".into(),
            "\x1b]8;;https://a.b\x1b\\link\x1b]8;;\x1b\\ fora".into(),
        ] {
            let mut original = screen(&text);
            let copy = redrawn(&mut original);
            let visible = |s: &Screen| -> Vec<Vec<(char, Color, Color, Flags)>> {
                let ignore = Flags::WRAPLINE;
                cells(s).iter().map(|l| l.iter().map(|c| (c.c, c.fg, c.bg, c.flags - ignore)).collect()).collect()
            };
            assert_eq!(visible(&copy), visible(&original), "{text:?}");
            assert_eq!(copy.term.grid().cursor.point, original.term.grid().cursor.point, "{text:?}");
        }
    }

    #[test]
    fn a_snapshot_keeps_modes_title_and_alternate_screen() {
        let mut original = screen("antes\x1b[?1049h\x1b[?2004h\x1b[?1003h\x1b[?1006h\x1b[?25l\x1b]0;assunto\x07dentro");
        assert!(original.in_alternate());
        let copy = redrawn(&mut original);
        assert_eq!(copy.term.mode(), original.term.mode());
        assert_eq!(copy.listener.with(|n| n.title.clone()).as_deref(), Some("assunto"));
    }

    #[test]
    fn questions_are_answered_here() {
        let mut screen = Screen::new(SIZE);
        assert_eq!(screen.feed(b"ab\x1b[6n"), b"\x1b[1;3R");
        assert!(screen.feed(b"\x1b[c").starts_with(b"\x1b[?"));
        let reply = String::from_utf8(screen.feed(b"\x1b]11;?\x07")).unwrap();
        assert!(reply.starts_with("\x1b]11;rgb:0f0f/1010/0e0e"), "{reply:?}");
        assert!(screen.feed(b"texto comum").is_empty());
    }

    #[test]
    fn an_unfinished_synchronized_update_is_not_lost() {
        let mut original = screen("\x1b[?2026hmeio");
        assert_eq!(cells(&redrawn(&mut original))[0][0].c, 'm');
    }

    #[test]
    fn resizing_keeps_the_text() {
        let mut original = screen("abcdefghijklmnopqrstuvwxyz");
        original.resize(Size { cols: 40, rows: 4 });
        let copy = redrawn(&mut original);
        let first: String = cells(&copy)[0].iter().map(|c| c.c).collect();
        assert_eq!(first.trim_end(), "abcdefghijklmnopqrstuvwxyz");
    }
}
