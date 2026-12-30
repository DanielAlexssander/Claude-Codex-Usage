//! Regras puras sobre o que aparece na tela de um terminal: estado, linha de atividade e assunto.
//! O estado é reconhecido pela forma das linhas do rodapé, nunca por uma frase solta.

use crate::sessions::TerminalState;

/// Linhas não vazias, de baixo para cima, onde o estado do terminal é procurado.
const TAIL_LINES: usize = 15;
/// Fim do parêntese na linha de andamento do Codex: `(12s • esc to interrupt)`.
const INTERRUPT_HINT: &str = "esc to interrupt)";
/// Marcadores que abrem a linha de andamento do Codex (além dos giradores em braille).
const CODEX_BULLETS: &[char] = &['•', '◦'];
/// Rodapé dos pedidos de aprovação do Codex.
const CODEX_CONFIRM: &str = "Press enter to confirm";
/// Começo do título do Codex quando ele espera uma resposta (o `!` pisca, alternando com `.`).
const CODEX_ACTION_TITLES: [&str; 2] = ["[ ! ] Action Required", "[ . ] Action Required"];
/// Marcador das mensagens de erro do Codex.
const CODEX_ERROR: &str = "■ ";
/// Começos do erro do Codex quando o uso ou os créditos da conta acabam.
const CODEX_LIMITS: [&str; 4] = [
    "You've hit your usage limit",
    "You hit your spend cap",
    "Your workspace is out of credits",
    "Quota exceeded",
];
/// Fim do erro de uma chave de API, projeto ou organização sem saldo ("Your API key has reached its spend limit.").
const CODEX_API_LIMIT: &str = "has reached its spend limit";
/// Símbolos que abrem a linha de andamento do Claude.
const CLAUDE_SPINNER: &[char] = &['✢', '✳', '✶', '✻', '✽', '·', '*'];
/// Fim da linha que o Claude deixa ao encerrar o turno com comandos em segundo plano:
/// `✻ Baked for 52s · 3 shells still running`.
const CLAUDE_STILL_RUNNING: &str = " still running";

/// No rodapé do Claude, enquanto ele espera o uso da conta voltar: `Continuing automatically at 4:10am`.
const CLAUDE_CONTINUES: &str = "Continuing automatically at ";

/// Os indicadores giratórios do Codex são caracteres braille.
fn is_spinner(c: char) -> bool {
    ('\u{2800}'..='\u{28FF}').contains(&c)
}

/// Assunto da sessão do Codex a partir do título do console.
pub fn codex_title(console_title: Option<&str>) -> Option<String> {
    let title = console_title?;
    let title = CODEX_ACTION_TITLES.iter().find_map(|prefix| title.strip_prefix(prefix)).unwrap_or(title);
    let title = title.trim_start_matches(|c: char| is_spinner(c) || c.is_whitespace() || c == '|').trim_end();
    let useful = !title.is_empty() && !title.to_ascii_lowercase().ends_with(".exe");
    useful.then(|| title.to_string())
}

fn bottom(lines: &[String]) -> impl Iterator<Item = &str> {
    lines.iter().rev().map(String::as_str).filter(|l| !l.trim().is_empty()).take(TAIL_LINES)
}

/// Alguma das últimas linhas, sem o recuo, passa no teste. O estado é reconhecido pela forma da
/// linha, e não por uma frase solta, que pode ser só texto da conversa, um diff ou um teste na tela.
fn any_line(lines: &[String], test: impl Fn(&str) -> bool) -> bool {
    bottom(lines).any(|l| test(l.trim_start()))
}

/// Linha de andamento do Codex: marcador ou girador no começo e o `(… esc to interrupt)`.
fn is_codex_status(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with(|c: char| CODEX_BULLETS.contains(&c) || is_spinner(c))
        && line.contains(INTERRUPT_HINT)
}

/// O Codex esconde a linha de andamento enquanto escreve a resposta, com a tarefa ainda rodando; o
/// girador do título continua. Ele também gira ao carregar os servidores MCP, sem tarefa nenhuma: por
/// isso, sozinho, só mantém o que já estava trabalhando (`was_busy`).
pub fn codex_state(title: Option<&str>, lines: Option<&[String]>, was_busy: bool) -> TerminalState {
    let Some(lines) = lines else { return TerminalState::Unknown };
    if any_line(lines, is_codex_status) {
        TerminalState::Working
    } else if any_line(lines, |l| l.starts_with(CODEX_CONFIRM)) || asks_in_title(title) {
        TerminalState::Waiting
    } else if was_busy && title.is_some_and(|t| t.starts_with(is_spinner)) {
        TerminalState::Working
    } else if codex_out_of_usage(lines) {
        TerminalState::Limited
    } else {
        TerminalState::Idle
    }
}

/// O último passo na tela é o erro de falta de uso. Depois de uma resposta nova (`• …`) ele é passado.
fn codex_out_of_usage(lines: &[String]) -> bool {
    let step = |l: &&str| l.starts_with(CODEX_ERROR) || l.starts_with(|c: char| CODEX_BULLETS.contains(&c));
    let last = bottom(lines).find(step).and_then(|l| l.strip_prefix(CODEX_ERROR));
    last.is_some_and(|message| {
        let message = message.replace('’', "'");
        CODEX_LIMITS.iter().any(|start| message.starts_with(start)) || message.contains(CODEX_API_LIMIT)
    })
}

fn asks_in_title(title: Option<&str>) -> bool {
    title.is_some_and(|t| CODEX_ACTION_TITLES.iter().any(|prefix| t.starts_with(prefix)))
}

pub fn claude_status_state(status: Option<&str>) -> TerminalState {
    match status {
        // "shell": encerrou o turno, mas espera um comando em segundo plano para continuar
        Some("busy" | "shell") => TerminalState::Working,
        Some("waiting") => TerminalState::Waiting,
        _ => TerminalState::Idle,
    }
}

/// Lista de opções para escolher: a marcada com `❯` (ou `>`) e outra alinhada com ela, logo acima ou
/// abaixo. A caixa em que se digita também começa com o símbolo, mas entre duas bordas.
pub fn shows_options(lines: &[String]) -> bool {
    let marked = |line: &str| {
        let text = line.trim_start().strip_prefix(['❯', '>'])?;
        let gap = text.len() - text.trim_start().len();
        (gap > 0 && !text.trim().is_empty()).then(|| line.chars().take_while(|c| c.is_whitespace()).count() + 1 + gap)
    };
    let starts_at = |line: &str, column: usize| line.chars().take_while(|c| c.is_whitespace()).count() == column;
    let shown: Vec<&str> = bottom(lines).collect();
    shown.windows(2).any(|pair| {
        let aligned = |option: &str, other: &str| marked(option).is_some_and(|column| starts_at(other, column));
        aligned(pair[0], pair[1]) || aligned(pair[1], pair[0])
    })
}

/// Pedido de permissão do Claude: a pergunta, a opção `1. Yes` e o rodapé `Esc to cancel`.
fn shows_permission_prompt(lines: &[String]) -> bool {
    any_line(lines, |l| l.contains("Do you want to"))
        && any_line(lines, |l| l.strip_prefix('❯').unwrap_or(l).trim_start().starts_with("1. Yes"))
        && any_line(lines, |l| l.starts_with("Esc to cancel"))
}

/// Estado do arquivo de sessão, corrigido quando a tela mostra um pedido de permissão.
pub fn claude_state(base: TerminalState, lines: &[String]) -> TerminalState {
    if shows_permission_prompt(lines) {
        TerminalState::Waiting
    } else {
        base
    }
}

/// Sem uso, o Claude mostra que vai continuar sozinho. A frase pode ser só citada na tela: vale apenas
/// para uma conversa que se sabe parada pelo limite.
pub fn claude_will_continue(lines: &[String]) -> bool {
    any_line(lines, |l| l.contains(CLAUDE_CONTINUES))
}

pub fn codex_activity(lines: &[String]) -> Option<String> {
    bottom(lines)
        .find(|l| is_codex_status(l))
        .map(|l| l.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end().to_string())
}

pub fn claude_activity(lines: &[String]) -> Option<String> {
    bottom(lines).find_map(|line| {
        let text = line.trim_start().strip_prefix(CLAUDE_SPINNER)?.strip_prefix(' ')?.trim();
        if text.contains('…') {
            return Some(text.to_string());
        }
        text.rsplit(" · ").next().filter(|last| last.ends_with(CLAUDE_STILL_RUNNING)).map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn codex_title_drops_the_spinner_and_executable_names() {
        assert_eq!(codex_title(Some("⠹ meu-projeto")).as_deref(), Some("meu-projeto"));
        assert_eq!(codex_title(Some("meu-projeto")).as_deref(), Some("meu-projeto"));
        assert_eq!(codex_title(Some(r"C:\Windows\system32\CMD.EXE")), None);
        assert_eq!(codex_title(Some("⠋ ")), None);
        assert_eq!(codex_title(Some("")), None);
        assert_eq!(codex_title(None), None);
    }

    #[test]
    fn codex_state_comes_from_the_bottom_of_the_screen() {
        let working = lines(&["• Working (12s • esc to interrupt)", "", "› "]);
        assert_eq!(codex_state(None, Some(&working), false), TerminalState::Working);
        let asking = lines(&["  Would you like to run the following command?", "  $ ls", "  Press enter to confirm"]);
        assert_eq!(codex_state(None, Some(&asking), false), TerminalState::Waiting);
        assert_eq!(codex_state(None, Some(&lines(&["Press enter to confirm or esc to cancel"])), false), TerminalState::Waiting);
        assert_eq!(codex_state(None, Some(&lines(&["› ", "  100% context left"])), false), TerminalState::Idle);
        assert_eq!(codex_state(None, None, false), TerminalState::Unknown);

        // o texto antigo, acima das últimas 15 linhas não vazias, não conta
        let mut old = lines(&["• Working (1s • esc to interrupt)"]);
        old.extend((0..15).flat_map(|n| [format!("linha {n}"), String::new()]));
        assert_eq!(codex_state(None, Some(&old), false), TerminalState::Idle);
    }

    #[test]
    fn claude_state_comes_from_the_status_and_the_permission_prompt() {
        assert_eq!(claude_status_state(Some("busy")), TerminalState::Working);
        assert_eq!(claude_status_state(Some("waiting")), TerminalState::Waiting);
        assert_eq!(claude_status_state(Some("shell")), TerminalState::Working, "espera um comando em segundo plano");
        assert_eq!(claude_status_state(Some("idle")), TerminalState::Idle);
        assert_eq!(claude_status_state(Some("outro")), TerminalState::Idle);
        assert_eq!(claude_status_state(None), TerminalState::Idle);

        let prompt = lines(&[" Do you want to proceed?", " ❯ 1. Yes", "   2. No", "", " Esc to cancel · Tab to amend"]);
        assert_eq!(claude_state(TerminalState::Working, &prompt), TerminalState::Waiting);
        assert_eq!(claude_state(TerminalState::Idle, &prompt), TerminalState::Waiting);
        // só uma das duas frases não é pedido de permissão
        assert_eq!(claude_state(TerminalState::Idle, &lines(&["Do you want to know?"])), TerminalState::Idle);
        assert_eq!(claude_state(TerminalState::Working, &lines(&["Esc to cancel"])), TerminalState::Working);
    }

    #[test]
    fn activity_is_the_progress_line_without_the_symbol() {
        let codex = lines(&["texto", "• Working (12s • esc to interrupt)", "", "› "]);
        assert_eq!(codex_activity(&codex).as_deref(), Some("Working (12s • esc to interrupt)"));
        assert_eq!(codex_activity(&lines(&["› "])), None);

        for symbol in ["✢", "✳", "✶", "✻", "✽", "·", "*"] {
            let screen = lines(&["  texto", &format!("{symbol} Forming… (1m 38s · ↓ 7.4k tokens)"), "> ", "  esc to interrupt"]);
            assert_eq!(claude_activity(&screen).as_deref(), Some("Forming… (1m 38s · ↓ 7.4k tokens)"), "{symbol}");
        }
        assert_eq!(claude_activity(&lines(&["* item sem reticências", "texto… solto"])), None);
    }

    #[test]
    fn activity_shows_the_commands_claude_is_waiting_for() {
        let footer = ["────────", "> ", "────────", "  ⏵⏵ auto mode on · 3 shells · ↓ to manage"];
        let screen = |line: &str| lines(&[&["  Volto em um minuto.", line], &footer[..]].concat());
        for (line, activity) in [
            ("✻ Sautéed for 52s · done 4:31 AM · 3 shells still running", Some("3 shells still running")),
            ("✻ Baked for 2s · 1 shell still running", Some("1 shell still running")),
            ("✻ Sautéed for 52s · done 4:31 AM", None),
            ("O rodapé mostra · 3 shells still running", None),
        ] {
            assert_eq!(claude_activity(&screen(line)).as_deref(), activity, "{line}");
        }
        // voltou a trabalhar: vale o andamento, e não a linha do turno anterior
        let again = lines(&["✻ Baked for 2s · 1 shell still running", "> continue", "* Imagining… (3s)", "> "]);
        assert_eq!(claude_activity(&again).as_deref(), Some("Imagining… (3s)"));
    }

    #[test]
    fn codex_status_text_quoted_on_screen_is_not_working() {
        for quoted in [
            r#"  "• Working (12s • esc to interrupt)","#,
            r#"+        let working = lines(&["• Working (12s • esc to interrupt)", "", "› "]);"#,
            r#"  42 -  • Working (12s • esc to interrupt)"#,
            "O rodapé mostra (esc to interrupt) enquanto trabalha",
            "• Aperte esc to interrupt para parar",
        ] {
            let screen = lines(&[quoted, "› "]);
            assert_eq!(codex_state(None, Some(&screen), false), TerminalState::Idle, "{quoted}");
            assert_eq!(codex_activity(&screen), None, "{quoted}");
        }
        for status in ["• Working (12s • esc to interrupt)", "  ◦ Preparando (0s • esc to interrupt) · 1 terminal", "⠹ Working (2s • esc to interrupt)"] {
            assert_eq!(codex_state(None, Some(&lines(&[status])), false), TerminalState::Working, "{status}");
        }
    }

    #[test]
    fn codex_waiting_needs_the_confirm_footer_at_the_start_of_a_line() {
        for quoted in [
            "  Would you like to run the following command?",
            r#"  "  Press enter to confirm","#,
            "+  Press enter to confirm",
            "A frase Press enter to confirm aparece no rodapé",
        ] {
            assert_eq!(codex_state(None, Some(&lines(&[quoted, "› "])), false), TerminalState::Idle, "{quoted}");
        }
    }

    #[test]
    fn claude_permission_text_quoted_on_screen_is_not_waiting() {
        for screen in [
            // sem a opção numerada
            lines(&["Do you want to proceed?", "Esc to cancel"]),
            // o teste deste repositório mostrado na tela
            lines(&[r#"let prompt = lines(&[" Do you want to proceed?", " ❯ 1. Yes", "", " Esc to cancel · Tab to amend"]);"#]),
            // um diff com o pedido
            lines(&["+ Do you want to proceed?", "+ ❯ 1. Yes", "+ Esc to cancel"]),
            // frases soltas numa explicação
            lines(&["O Claude pergunta Do you want to proceed, com 1. Yes e Esc to cancel"]),
        ] {
            assert_eq!(claude_state(TerminalState::Idle, &screen), TerminalState::Idle, "{screen:?}");
        }
        // o cursor pode estar em outra opção
        let other = lines(&[" Do you want to make this edit?", "   1. Yes", " ❯ 2. No", " Esc to cancel"]);
        assert_eq!(claude_state(TerminalState::Working, &other), TerminalState::Waiting);
    }

    #[test]
    fn claude_activity_only_looks_at_the_bottom_of_the_screen() {
        let mut screen = lines(&["✻ Forming… (2s)"]);
        screen.extend((0..15).map(|n| format!("linha {n}")));
        assert_eq!(claude_activity(&screen), None);
    }

    #[test]
    fn codex_keeps_working_while_it_hides_the_progress_line_to_write() {
        let line = lines(&["• Working (12s • esc to interrupt)", "› "]);
        let writing = lines(&["• Aqui está a resposta, ainda sendo escrita", "› "]);
        let state = |title, screen: &[String], was_busy| codex_state(Some(title), Some(screen), was_busy);
        assert_eq!(state("⠹ api", &line, false), TerminalState::Working);
        assert_eq!(state("⠼ api", &writing, true), TerminalState::Working, "não pisca parado");
        assert_eq!(state("api", &writing, true), TerminalState::Idle, "sem girador, terminou");
        assert_eq!(state("⠼ api", &writing, false), TerminalState::Idle, "carregando os servidores MCP");
        assert_eq!(codex_state(Some("⠼ api"), None, true), TerminalState::Unknown);
    }

    #[test]
    fn claude_shows_that_it_will_continue() {
        assert!(claude_will_continue(&lines(&["────", "❯ ", "────", "  Continuing automatically at 4:10am"])));
        for other in ["  ⎿  Usage limit reset · Continuing automatically", "  ? for shortcuts"] {
            assert!(!claude_will_continue(&lines(&[other])), "{other}");
        }
    }

    #[test]
    fn options_are_a_marked_line_aligned_with_another() {
        let trust = [" Trust this folder?", "", r" C:\Users\a", "", " ❯ No, exit", "   Yes, I trust this folder"];
        assert!(shows_options(&lines(&trust)));
        assert!(shows_options(&lines(&["   No, exit", " > Yes, I trust this folder", "", " Enter to confirm"])));
        for other in [
            lines(&["────────", "❯ Try \"fix lint errors\"", "────────", "  ? for shortcuts"]),
            lines(&["────────", "❯ ", "  texto"]),
            lines(&["Trust this folder?"]),
            lines(&[]),
        ] {
            assert!(!shows_options(&other), "{other:?}");
        }
    }

    #[test]
    fn codex_out_of_usage_is_the_last_step_on_the_screen() {
        let state = |list: &[&str]| codex_state(Some("api"), Some(&lines(list)), true);
        for message in [
            "■ You’ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro) or try again at 3:04 PM.",
            "■ You've hit your usage limit for GPT-5. Switch to another model now, or try again later.",
            "■ Your workspace is out of credits. Ask your workspace owner to refill in order to continue.",
            "■ Your API key has reached its spend limit.",
            "■ You hit your spend cap set in your workspace. Increase your spend cap to continue.",
        ] {
            assert_eq!(state(&["• Ran ls", message, "", "› "]), TerminalState::Limited, "{message}");
            assert_eq!(state(&[message, "› continue", "• Pronto, terminei.", "› "]), TerminalState::Idle, "voltou a responder");
            assert_eq!(state(&[message, "• Working (2s • esc to interrupt)", "› "]), TerminalState::Working);
        }
        assert_eq!(state(&["■ Conversation interrupted", "› "]), TerminalState::Idle);
        assert_eq!(state(&["■ Your API key is invalid.", "› "]), TerminalState::Idle, "outro erro");
        assert_eq!(state(&["• O erro é: You've hit your usage limit", "› "]), TerminalState::Idle, "só citado na conversa");
    }

    #[test]
    fn codex_asks_in_the_title() {
        let screen = lines(&["  Qual opção?", "› "]);
        for title in ["[ ! ] Action Required | api", "[ . ] Action Required | api"] {
            assert_eq!(codex_state(Some(title), Some(&screen), true), TerminalState::Waiting, "{title}");
            assert_eq!(codex_title(Some(title)).as_deref(), Some("api"), "o assunto não pisca junto");
        }
        // com uma pergunta pendente ele pode seguir trabalhando
        let working = lines(&["• Working (12s • esc to interrupt)", "› "]);
        assert_eq!(codex_state(Some("[ ! ] Action Required | api"), Some(&working), true), TerminalState::Working);
        assert_eq!(codex_title(Some("[ ! ] Action Required")), None);
    }
}
