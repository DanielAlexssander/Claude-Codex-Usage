//! Estilo "ilha": a janela do widget vira uma pílula centralizada numa borda da tela.
//!
//! A janela tem tamanho fixo (o da ilha aberta) e é transparente. Fechada, ela ignora o mouse
//! (os cliques passam para o que está embaixo) e uma thread acompanha o cursor: quando ele para
//! sobre a pílula, a ilha abre, passa a receber cliques e a interface anima a expansão.
//! Assim a animação é só CSS, sem redimensionar nem mover a janela.

use crate::state::AppState;
use crate::windows::{self, Rect};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

/// Folga entre a pílula e a borda da janela (espaço da sombra). Igual a `--isl-pad` no CSS.
const PAD: f64 = 10.0;
/// Pílula fechada no topo/base e nas laterais (px lógicos). Igual ao `island.css`.
const COLLAPSED_H: (f64, f64) = (128.0, 36.0);
const COLLAPSED_V: (f64, f64) = (36.0, 112.0);
/// Ilha aberta (px lógicos). Igual ao `island.css`.
const EXPANDED: (f64, f64) = (300.0, 184.0);
/// Janela fixa: a ilha aberta mais a folga.
pub const WINDOW: (f64, f64) = (EXPANDED.0 + 2.0 * PAD, EXPANDED.1 + 2.0 * PAD);

const TICK: Duration = Duration::from_millis(40);
const IDLE: Duration = Duration::from_millis(300);
/// O cursor precisa parar um instante sobre a pílula (evita abrir só de passar por cima).
const OPEN_DELAY: Duration = Duration::from_millis(120);
const CLOSE_DELAY: Duration = Duration::from_millis(250);
/// Tolerância ao redor da ilha aberta antes de começar a fechar (px lógicos).
const LEAVE_SLACK: f64 = 8.0;

static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn parse(s: &str) -> Edge {
        match s {
            "bottom" => Edge::Bottom,
            "left" => Edge::Left,
            "right" => Edge::Right,
            _ => Edge::Top,
        }
    }
    fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

pub fn enabled(app: &AppHandle) -> bool {
    app.state::<AppState>().settings.lock().unwrap().widget_style == "island"
}

fn edge(app: &AppHandle) -> Edge {
    Edge::parse(&app.state::<AppState>().settings.lock().unwrap().island_edge)
}

fn scaled((w, h): (f64, f64), scale: f64) -> (i32, i32) {
    ((w * scale).round() as i32, (h * scale).round() as i32)
}

/// Posição da janela (w×h físicos) centralizada na borda escolhida da área útil.
pub(crate) fn window_pos(edge: Edge, wa: Rect, (w, h): (i32, i32)) -> (i32, i32) {
    match edge {
        Edge::Top => (wa.cx() - w / 2, wa.y),
        Edge::Bottom => (wa.cx() - w / 2, wa.y + wa.h - h),
        Edge::Left => (wa.x, wa.cy() - h / 2),
        Edge::Right => (wa.x + wa.w - w, wa.cy() - h / 2),
    }
}

/// Retângulo da pílula (fechada ou aberta) dentro da janela, em px físicos.
pub(crate) fn pill_rect(edge: Edge, open: bool, win: Rect, scale: f64) -> Rect {
    let size = if open {
        EXPANDED
    } else if edge.vertical() {
        COLLAPSED_V
    } else {
        COLLAPSED_H
    };
    let (w, h) = scaled(size, scale);
    let pad = (PAD * scale).round() as i32;
    let (x, y) = match edge {
        Edge::Top => (win.cx() - w / 2, win.y + pad),
        Edge::Bottom => (win.cx() - w / 2, win.y + win.h - pad - h),
        Edge::Left => (win.x + pad, win.cy() - h / 2),
        Edge::Right => (win.x + win.w - pad - w, win.cy() - h / 2),
    };
    Rect { x, y, w, h }
}

/// Monitor da ilha: o mesmo em que o widget círculo foi deixado, ou o principal.
fn work_area(app: &AppHandle) -> Option<(Rect, f64)> {
    let hint = app.state::<AppState>().settings.lock().unwrap().widget_pos;
    match hint {
        // centro aproximado do disco (52 = metade da janela de 104 px)
        Some((x, y)) => windows::work_area_at(app, x + 52, y + 52),
        None => windows::primary_work_area(app),
    }
}

/// Centraliza a janela da ilha na borda escolhida.
pub fn place(app: &AppHandle) {
    let Some(w) = app.get_webview_window(windows::WIDGET) else { return };
    let Some((wa, scale)) = work_area(app) else { return };
    let (x, y) = window_pos(edge(app), wa, scaled(WINDOW, scale));
    let _ = w.set_position(PhysicalPosition::new(x, y));
}

/// Abre/fecha a ilha: aberta recebe cliques; fechada deixa o mouse passar.
fn set_open(app: &AppHandle, open: bool) {
    OPEN.store(open, Ordering::Relaxed);
    if let Some(w) = app.get_webview_window(windows::WIDGET) {
        let _ = w.set_ignore_cursor_events(enabled(app) && !open);
    }
    let _ = app.emit_to(windows::WIDGET, "island-open", open);
}

/// Ajusta a janela ao estilo atual (ilha começa fechada; o círculo sempre recebe cliques).
pub fn sync_mode(app: &AppHandle) {
    set_open(app, false);
}

/// Onde o painel abre quando a âncora é a ilha: centralizado junto à pílula, para dentro da tela.
pub fn panel_position(app: &AppHandle, (pw, ph): (i32, i32), gap: i32) -> Option<(i32, i32)> {
    if !enabled(app) {
        return None;
    }
    let w = app.get_webview_window(windows::WIDGET)?;
    let win = windows::window_rect(&w)?;
    let scale = w.scale_factor().ok()?;
    let pill = pill_rect(edge(app), false, win, scale);
    Some(panel_next_to(edge(app), pill, (pw, ph), gap))
}

fn panel_next_to(edge: Edge, pill: Rect, (pw, ph): (i32, i32), gap: i32) -> (i32, i32) {
    match edge {
        Edge::Top => (pill.cx() - pw / 2, pill.y + pill.h + gap),
        Edge::Bottom => (pill.cx() - pw / 2, pill.y - gap - ph),
        Edge::Left => (pill.x + pill.w + gap, pill.cy() - ph / 2),
        Edge::Right => (pill.x - gap - pw, pill.cy() - ph / 2),
    }
}

/// Decide quando abrir/fechar a partir das amostras do cursor.
#[derive(Default)]
struct Hover {
    inside_since: Option<Instant>,
    outside_since: Option<Instant>,
}

impl Hover {
    /// `blocked`: o painel está aberto (a ilha fica fechada). Devolve o novo estado quando muda.
    fn step(&mut self, open: bool, inside: bool, blocked: bool, now: Instant) -> Option<bool> {
        if blocked {
            *self = Hover::default();
            return open.then_some(false);
        }
        if inside {
            self.outside_since = None;
        } else {
            self.inside_since = None;
        }
        let (since, delay, next) = match (open, inside) {
            (false, true) => (*self.inside_since.get_or_insert(now), OPEN_DELAY, true),
            (true, false) => (*self.outside_since.get_or_insert(now), CLOSE_DELAY, false),
            _ => return None,
        };
        if now.duration_since(since) >= delay {
            *self = Hover::default();
            Some(next)
        } else {
            None
        }
    }
}

/// O que o vigia lê do sistema a cada volta (px físicos).
struct Reading {
    win: Rect,
    scale: f64,
    cursor: (i32, i32),
    panel_open: bool,
}

/// O cursor está sobre a ilha? Aberta, vale a área maior, com a tolerância de saída.
fn over_island(edge: Edge, open: bool, win: Rect, scale: f64, (x, y): (i32, i32)) -> bool {
    let pill = pill_rect(edge, open, win, scale);
    let zone = if open { pill.inflate((LEAVE_SLACK * scale).round() as i32) } else { pill };
    zone.contains(x, y)
}

/// Windows: o vigia lê tudo da própria thread. Cada getter do Tauri manda uma mensagem à thread
/// principal e espera a resposta (6 por volta, até 25 voltas por segundo); estas funções do Win32
/// só consultam o sistema. A thread herda o DPI por monitor que o tao define para o processo,
/// então os valores são os mesmos (px físicos).
#[cfg(target_os = "windows")]
mod reader {
    use super::Reading;
    use crate::windows::{self, Rect};
    use tauri::{AppHandle, Manager};
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowRect, IsWindow, IsWindowVisible,
    };

    /// HWND de uma janela do app: pedido à thread principal uma vez (e de novo se ela for recriada).
    #[derive(Default)]
    struct Handle(Option<HWND>);

    impl Handle {
        fn get(&mut self, app: &AppHandle, label: &str) -> Option<HWND> {
            self.get_with(|| {
                app.get_webview_window(label).and_then(|w| w.hwnd().ok()).map(|h| h.0 as HWND)
            })
        }

        /// `ask` só é chamado sem HWND guardado ou quando a janela dele já não existe.
        fn get_with(&mut self, ask: impl FnOnce() -> Option<HWND>) -> Option<HWND> {
            if let Some(h) = self.0.filter(|&h| exists(h)) {
                return Some(h);
            }
            self.0 = ask();
            self.0
        }
    }

    #[derive(Default)]
    pub(super) struct Reader {
        widget: Handle,
        panel: Handle,
    }

    impl Reader {
        /// `None` quando o widget não está na tela (ou o sistema não informa o cursor).
        pub(super) fn read(&mut self, app: &AppHandle) -> Option<Reading> {
            let widget = self.widget.get(app, windows::WIDGET)?;
            if !is_visible(widget) {
                return None;
            }
            Some(Reading {
                win: window_rect(widget)?,
                scale: scale_factor(widget)?,
                cursor: cursor_position()?,
                panel_open: self.panel.get(app, windows::PANEL).is_some_and(is_visible),
            })
        }
    }

    fn exists(h: HWND) -> bool {
        // SAFETY: só consulta; aceita qualquer valor, inclusive o de uma janela já destruída.
        unsafe { IsWindow(h) != 0 }
    }

    fn is_visible(h: HWND) -> bool {
        // SAFETY: só consulta; um HWND inválido dá `false`.
        unsafe { IsWindowVisible(h) != 0 }
    }

    fn window_rect(h: HWND) -> Option<Rect> {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: só escreve em `r`; um HWND inválido faz a chamada falhar.
        let ok = unsafe { GetWindowRect(h, &mut r) } != 0;
        ok.then(|| Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top })
    }

    /// A mesma conta do `scale_factor` do Tauri: DPI da janela / 96.
    fn scale_factor(h: HWND) -> Option<f64> {
        // SAFETY: só consulta; devolve 0 para um HWND inválido.
        let dpi = unsafe { GetDpiForWindow(h) };
        (dpi > 0).then(|| f64::from(dpi) / 96.0)
    }

    fn cursor_position() -> Option<(i32, i32)> {
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: só escreve em `p`.
        let ok = unsafe { GetCursorPos(&mut p) } != 0;
        ok.then_some((p.x, p.y))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, ShowWindow, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_POPUP,
        };

        /// Janela de teste fora da tela: não aparece para quem está usando o PC nem pega o foco.
        const OFF_SCREEN: Rect = Rect { x: -32000, y: -32000, w: 320, h: 204 };

        fn test_window() -> HWND {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let r = OFF_SCREEN;
            // SAFETY: classe do sistema, sem pai, menu nem parâmetros; o nome é opcional.
            let h = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!h.is_null(), "a janela de teste não foi criada");
            h
        }

        fn show(h: HWND, visible: bool) {
            // SAFETY: janela criada por este teste, na própria thread.
            unsafe { ShowWindow(h, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }

        fn destroy(h: HWND) {
            // SAFETY: janela criada por este teste, na própria thread.
            unsafe { DestroyWindow(h) };
        }

        #[test]
        fn reads_the_live_state_of_the_window() {
            let h = test_window();
            assert!(exists(h));
            assert!(!is_visible(h));
            assert_eq!(window_rect(h), Some(OFF_SCREEN));
            assert!(scale_factor(h).is_some_and(|s| s >= 1.0));
            show(h, true);
            assert!(is_visible(h));
            show(h, false);
            assert!(!is_visible(h));
            destroy(h);
            assert!(!exists(h), "janela destruída: o vigia pede o HWND de novo");
            assert_eq!(window_rect(h), None);
            assert_eq!(scale_factor(h), None);
        }

        #[test]
        fn handle_is_asked_once_and_again_after_the_window_is_gone() {
            let first = test_window();
            let mut handle = Handle::default();
            assert_eq!(handle.get_with(|| Some(first)), Some(first));
            let again = handle.get_with(|| panic!("HWND guardado: não pergunta de novo"));
            assert_eq!(again, Some(first));
            // criada antes de destruir a primeira, para o Windows não repetir o HWND
            let second = test_window();
            destroy(first);
            assert_eq!(handle.get_with(|| Some(second)), Some(second));
            destroy(second);
        }

        #[test]
        fn reading_does_not_wait_for_the_thread_that_owns_the_window() {
            let h = test_window();
            let raw = h as usize;
            let (tx, rx) = mpsc::channel();
            let other = std::thread::spawn(move || {
                let h = raw as HWND;
                let read = (exists(h), is_visible(h), window_rect(h), scale_factor(h).is_some());
                tx.send(read).ok();
            });
            // a thread dona da janela fica parada aqui, sem tratar mensagens
            let read = rx.recv_timeout(Duration::from_secs(5));
            assert_eq!(read, Ok((true, false, Some(OFF_SCREEN), true)));
            other.join().expect("a thread de leitura terminou mal");
            destroy(h);
        }

        /// `cargo test island_sample_cost -- --ignored --nocapture`
        #[test]
        #[ignore = "medição"]
        fn island_sample_cost() {
            const ROUNDS: u32 = 100_000;
            let h = test_window();
            show(h, true);
            let start = Instant::now();
            for _ in 0..ROUNDS {
                let h = std::hint::black_box(h);
                std::hint::black_box((
                    exists(h),
                    is_visible(h),
                    window_rect(h),
                    scale_factor(h),
                    cursor_position(),
                    exists(h),
                    is_visible(h),
                ));
            }
            let per_round = start.elapsed() / ROUNDS;
            destroy(h);
            println!("amostra da ilha: {per_round:?} por volta ({ROUNDS} voltas)");
        }
    }
}

/// macOS (e demais): como antes, pelos getters do Tauri.
#[cfg(not(target_os = "windows"))]
mod reader {
    use super::Reading;
    use crate::windows;
    use tauri::{AppHandle, Manager};

    #[derive(Default)]
    pub(super) struct Reader {}

    impl Reader {
        pub(super) fn read(&mut self, app: &AppHandle) -> Option<Reading> {
            let w = app.get_webview_window(windows::WIDGET)?;
            if !w.is_visible().unwrap_or(false) {
                return None;
            }
            let win = windows::window_rect(&w)?;
            let scale = w.scale_factor().ok()?;
            let cursor = app.cursor_position().ok()?;
            let panel_open = app
                .get_webview_window(windows::PANEL)
                .is_some_and(|p| p.is_visible().unwrap_or(false));
            Some(Reading { win, scale, cursor: (cursor.x as i32, cursor.y as i32), panel_open })
        }
    }
}

/// (cursor sobre a ilha?, painel aberto?) — `None` quando a ilha não está em uso.
fn sample(app: &AppHandle, reader: &mut reader::Reader) -> Option<(bool, bool)> {
    if !enabled(app) {
        return None;
    }
    let r = reader.read(app)?;
    let open = OPEN.load(Ordering::Relaxed);
    Some((over_island(edge(app), open, r.win, r.scale, r.cursor), r.panel_open))
}

/// Acompanha o cursor e abre/fecha a ilha. Fora do estilo ilha, só dorme.
pub fn start_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut hover = Hover::default();
        let mut reader = reader::Reader::default();
        loop {
            let Some((inside, panel_open)) = sample(&app, &mut reader) else {
                hover = Hover::default();
                std::thread::sleep(IDLE);
                continue;
            };
            let open = OPEN.load(Ordering::Relaxed);
            if let Some(next) = hover.step(open, inside, panel_open, Instant::now()) {
                // grava já, para a próxima amostra usar o retângulo certo
                OPEN.store(next, Ordering::Relaxed);
                let h = app.clone();
                let _ = app.run_on_main_thread(move || set_open(&h, next));
            }
            std::thread::sleep(TICK);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WA: Rect = Rect { x: 0, y: 0, w: 1920, h: 1040 };

    #[test]
    fn window_is_centered_on_each_edge() {
        let size = scaled(WINDOW, 1.0);
        assert_eq!(size, (320, 204));
        assert_eq!(window_pos(Edge::Top, WA, size), (800, 0));
        assert_eq!(window_pos(Edge::Bottom, WA, size), (800, 836));
        assert_eq!(window_pos(Edge::Left, WA, size), (0, 418));
        assert_eq!(window_pos(Edge::Right, WA, size), (1600, 418));
    }

    #[test]
    fn pill_hugs_the_chosen_edge_and_scales() {
        let win = Rect { x: 800, y: 0, w: 320, h: 204 };
        assert_eq!(pill_rect(Edge::Top, false, win, 1.0), Rect { x: 896, y: 10, w: 128, h: 36 });
        assert_eq!(pill_rect(Edge::Top, true, win, 1.0), Rect { x: 810, y: 10, w: 300, h: 184 });
        assert_eq!(pill_rect(Edge::Bottom, false, win, 1.0), Rect { x: 896, y: 158, w: 128, h: 36 });
        let side = Rect { x: 0, y: 418, w: 320, h: 204 };
        assert_eq!(pill_rect(Edge::Left, false, side, 1.0), Rect { x: 10, y: 464, w: 36, h: 112 });
        let right = Rect { x: 1600, y: 418, w: 320, h: 204 };
        assert_eq!(pill_rect(Edge::Right, false, right, 1.0), Rect { x: 1874, y: 464, w: 36, h: 112 });
        let hi = Rect { x: 0, y: 0, w: 480, h: 306 };
        assert_eq!(pill_rect(Edge::Top, false, hi, 1.5), Rect { x: 144, y: 15, w: 192, h: 54 });
    }

    #[test]
    fn panel_opens_inward_centered_on_the_pill() {
        let pill = Rect { x: 896, y: 10, w: 128, h: 36 };
        assert_eq!(panel_next_to(Edge::Top, pill, (420, 560), 10), (750, 56));
        assert_eq!(panel_next_to(Edge::Bottom, pill, (420, 560), 10), (750, -560));
        let side = Rect { x: 10, y: 464, w: 36, h: 112 };
        assert_eq!(panel_next_to(Edge::Left, side, (420, 560), 10), (56, 240));
        assert_eq!(panel_next_to(Edge::Right, side, (420, 560), 10), (-420, 240));
    }

    #[test]
    fn hover_opens_after_a_pause_and_closes_after_leaving() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut h = Hover::default();
        assert_eq!(h.step(false, true, false, ms(0)), None);
        assert_eq!(h.step(false, false, false, ms(60)), None, "passou direto: não abre");
        assert_eq!(h.step(false, true, false, ms(80)), None);
        assert_eq!(h.step(false, true, false, ms(200)), Some(true));
        assert_eq!(h.step(true, true, false, ms(240)), None);
        assert_eq!(h.step(true, false, false, ms(280)), None);
        assert_eq!(h.step(true, true, false, ms(300)), None, "voltou a tempo: continua aberta");
        assert_eq!(h.step(true, false, false, ms(320)), None);
        assert_eq!(h.step(true, false, false, ms(570)), Some(false));
    }

    /// A decisão como era antes, dentro do `sample`. A comparação com ela caracteriza só a decisão
    /// (zona + `Hover`), não a leitura do cursor e da janela.
    fn old_inside(edge: Edge, open: bool, win: Rect, scale: f64, (x, y): (i32, i32)) -> bool {
        let pill = pill_rect(edge, open, win, scale);
        let zone = if open { pill.inflate((LEAVE_SLACK * scale).round() as i32) } else { pill };
        zone.contains(x, y)
    }

    /// Roteiro de (cursor, painel aberto): pausas de 1 a 12 voltas sobre a pílula, dentro da
    /// janela, na beira da tolerância e longe dela. Sorteio fixo, para o teste se repetir igual.
    fn cursor_script(edge: Edge, win: Rect, scale: f64) -> Vec<((i32, i32), bool)> {
        let mut seed = 7u64;
        let mut next = move |n: i32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            ((seed >> 33) % n as u64) as i32
        };
        let pill = pill_rect(edge, false, win, scale);
        let slack = pill_rect(edge, true, win, scale).inflate((LEAVE_SLACK * scale).round() as i32);
        let mut script = Vec::new();
        for _ in 0..600 {
            let cursor = match next(4) {
                0 => (pill.cx(), pill.cy()),
                1 => (win.x + next(win.w), win.y + next(win.h)),
                // de 2 px para dentro a 2 px para fora de um dos lados da área de tolerância
                2 if next(2) == 0 => (slack.x - 2 + next(5), slack.y + next(slack.h)),
                2 => (slack.x + next(slack.w), slack.y + slack.h - 3 + next(5)),
                _ => (win.x + 5000, win.y + 3000),
            };
            let panel_open = next(10) == 0;
            let ticks = 1 + next(12);
            script.extend((0..ticks).map(|_| (cursor, panel_open)));
        }
        script
    }

    /// Passa o roteiro pelo `Hover`, uma amostra a cada `TICK`; devolve (volta, novo estado).
    fn replay(
        inside: impl Fn(bool, (i32, i32)) -> bool,
        script: &[((i32, i32), bool)],
    ) -> Vec<(usize, bool)> {
        let t0 = Instant::now();
        let mut hover = Hover::default();
        let mut open = false;
        let mut changes = Vec::new();
        for (i, &(cursor, panel_open)) in script.iter().enumerate() {
            let now = t0 + TICK * i as u32;
            if let Some(next) = hover.step(open, inside(open, cursor), panel_open, now) {
                open = next;
                changes.push((i, next));
            }
        }
        changes
    }

    #[test]
    fn a_short_script_opens_and_closes_at_fixed_ticks() {
        let win = Rect { x: 800, y: 0, w: 320, h: 204 };
        let pill = (960, 28);
        // tolerância da ilha aberta: x de 802 a 1117 (a pílula aberta começa em 810)
        let (in_slack, beyond) = ((803, 100), (801, 100));
        let script: Vec<_> = [(pill, 6), (in_slack, 4), (beyond, 10), (pill, 6)]
            .into_iter()
            .flat_map(|(cursor, ticks)| (0..ticks).map(move |_| (cursor, false)))
            .chain([(pill, true)])
            .collect();
        let changes = replay(|open, c| over_island(Edge::Top, open, win, 1.0, c), &script);
        // abre 120 ms depois de parar; fecha na 1ª volta com 250 ms fora; o painel fecha na hora
        assert_eq!(changes, [(3, true), (17, false), (23, true), (26, false)]);
    }

    #[test]
    fn over_island_decides_like_the_old_sample() {
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            for scale in [1.0, 1.25, 1.5] {
                let size = scaled(WINDOW, scale);
                let (x, y) = window_pos(edge, WA, size);
                let win = Rect { x, y, w: size.0, h: size.1 };
                let script = cursor_script(edge, win, scale);
                let old = replay(|open, c| old_inside(edge, open, win, scale, c), &script);
                let new = replay(|open, c| over_island(edge, open, win, scale, c), &script);
                assert!(old.len() > 20, "roteiro fraco em {edge:?} {scale}: {}", old.len());
                assert_eq!(new, old, "{edge:?} {scale}");
            }
        }
    }

    #[test]
    fn open_panel_keeps_the_island_closed() {
        let t0 = Instant::now();
        let mut h = Hover::default();
        assert_eq!(h.step(true, true, true, t0), Some(false));
        assert_eq!(h.step(false, true, true, t0 + Duration::from_secs(1)), None);
    }
}
