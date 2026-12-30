//! Avisos do Claude Code sobre continuar sozinho quando o uso da conta voltar.
//!
//! Perto do limite o Claude encerra a resposta normalmente e só depois agenda a continuação: não há
//! mensagem de erro, e estes avisos são o único sinal de que a tarefa parou no meio.

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    /// vai continuar sozinho; `resets_at` em ms epoch, se deu para entender a hora
    Scheduled { said_at: i64, resets_at: Option<i64> },
    /// não vai mais continuar sozinho
    Cancelled,
    /// o uso voltou
    Over,
}

/// Os avisos são curtos: uma linha maior é outra coisa, e não vale a leitura.
const MAX_LINE: usize = 4096;
/// Saída de um comando da CLI (`/rate-limit-options`), gravada como texto do usuário.
const COMMAND_OUTPUT: &str = "<local-command-stdout>";
/// O aviso pode sair logo depois da hora que ele mesmo informa.
const LATE: TimeDelta = TimeDelta::minutes(10);

#[derive(Deserialize)]
struct Line {
    subtype: Option<String>,
    timestamp: String,
    content: Option<Value>,
    message: Option<Value>,
}

/// O aviso numa linha do registro do tipo `kind`, se ela for um.
pub(super) fn read(kind: &str, line: &[u8]) -> Option<Notice> {
    if line.len() > MAX_LINE || !matches!(kind, "system" | "user") {
        return None;
    }
    let line: Line = serde_json::from_slice(line).ok()?;
    let said_at = DateTime::parse_from_rfc3339(&line.timestamp).ok()?.with_timezone(&Local);
    if kind == "system" {
        let text = line.content.as_ref().filter(|_| line.subtype.as_deref() == Some("informational"))?;
        return understand(text.as_str()?, &said_at);
    }
    let text = line.message.as_ref()?.get("content")?.as_str()?.strip_prefix(COMMAND_OUTPUT)?;
    understand(text, &said_at)
}

fn understand<Tz: TimeZone>(text: &str, said_at: &DateTime<Tz>) -> Option<Notice> {
    if text.starts_with("Automatic continue ") {
        return Some(Notice::Cancelled);
    }
    if text.starts_with("Usage limit reset") || text.starts_with("Usage limit available again") {
        return Some(Notice::Over);
    }
    let about_limit = text.starts_with("Usage limit reached") || text.starts_with("Claude Code will ");
    let (_, when) = text.split_once("continue automatically").filter(|_| about_limit)?;
    let resets_at = reset_time(when, said_at).map(|at| at.timestamp_millis());
    Some(Notice::Scheduled { said_at: said_at.timestamp_millis(), resets_at })
}

/// ` at 11:10pm` ou ` at Dec 23, 6am. Keep this session…`, no fuso de `said_at`.
fn reset_time<Tz: TimeZone>(when: &str, said_at: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let when = when.strip_prefix(" at ")?.split(['.', '<']).next()?.trim();
    let (day, time) = when.rsplit_once(", ").map_or((None, when), |(day, time)| (Some(day), time));
    let time = clock(time)?;
    let today = said_at.date_naive();
    let on = |date: NaiveDate| said_at.timezone().from_local_datetime(&date.and_time(time)).earliest();
    let Some(day) = day else {
        let next = on(today)?;
        return if next < said_at.clone() - LATE { on(today.checked_add_days(Days::new(1))?) } else { Some(next) };
    };
    let in_year = |year: i32| NaiveDate::parse_from_str(&format!("{day} {year}"), "%b %d %Y").ok();
    // em dezembro, uma data de janeiro é do ano seguinte
    let date = in_year(today.year()).filter(|date| *date >= today).or_else(|| in_year(today.year() + 1))?;
    on(date)
}

/// `11:10pm`, `6am` ou `23:10`.
fn clock(text: &str) -> Option<NaiveTime> {
    let text = text.trim().to_ascii_lowercase();
    let half = [("am", 0), ("pm", 12)].into_iter().find_map(|(end, add)| Some((text.strip_suffix(end)?.trim_end(), add)));
    let digits = half.map_or(text.as_str(), |(digits, _)| digits);
    let (hour, minute) = digits.split_once(':').unwrap_or((digits, "0"));
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match half {
        Some((_, add)) => (1..=12).contains(&hour).then_some(hour % 12 + add)?,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn brasilia(time: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("{time}-03:00")).unwrap()
    }

    fn resets(text: &str, said_at: &str) -> Option<DateTime<FixedOffset>> {
        match understand(text, &brasilia(said_at)) {
            Some(Notice::Scheduled { resets_at, .. }) => {
                resets_at.map(|ms| DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&brasilia(said_at).timezone()))
            }
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn the_time_in_the_notice_is_the_next_one() {
        let reached = |when: &str| format!("Usage limit reached · set to continue automatically {when}");
        for (when, said_at, expected) in [
            ("at 11:10pm", "2026-12-29T21:32:55", "2026-12-29T23:10:00"),
            ("at 2am", "2026-12-24T01:13:36", "2026-12-24T02:00:00"),
            ("at 2:30am", "2026-12-24T22:00:00", "2026-12-25T02:30:00"),
            ("at 12am", "2026-12-31T20:00:00", "2027-01-01T00:00:00"),
            ("at 12:15pm", "2026-12-31T09:00:00", "2026-12-31T12:15:00"),
            ("at 23:10", "2026-12-29T21:32:55", "2026-12-29T23:10:00"),
            ("at 4pm", "2026-12-23T16:00:20", "2026-12-23T16:00:00"),
            ("at Jan 2, 6am", "2026-12-31T20:00:00", "2027-01-02T06:00:00"),
        ] {
            assert_eq!(resets(&reached(when), said_at), Some(brasilia(expected)), "{when}");
        }
        for unclear in ["shortly", "at 25pm", "at noon", "at Dec 40, 6am", ""] {
            assert_eq!(resets(&reached(unclear), "2026-12-29T21:00:00"), None, "{unclear}");
        }
        let again = "Usage limit reached again · set to continue automatically at 9:30pm";
        assert_eq!(resets(again, "2026-12-29T21:00:00"), Some(brasilia("2026-12-29T21:30:00")));
        let asked = "Claude Code will continue automatically at Dec 23, 6am. Keep this session open; it may still pause for permission prompts.</local-command-stdout>";
        assert_eq!(resets(asked, "2026-12-22T21:00:00"), Some(brasilia("2026-12-23T06:00:00")));
    }

    #[test]
    fn only_notices_of_the_cli_count() {
        let at = "2026-12-30T00:38:21.400Z";
        let system = |text: &str| serde_json::json!({ "type": "system", "subtype": "informational", "timestamp": at, "content": text }).to_string();
        let user = |text: &str| serde_json::json!({ "type": "user", "timestamp": at, "message": { "content": text } }).to_string();
        let of = |kind: &str, line: String| read(kind, line.as_bytes());

        assert_eq!(of("system", system("Automatic continue cancelled · /rate-limit-options to wait again")), Some(Notice::Cancelled));
        assert_eq!(of("system", system("Usage limit reset · Continuing automatically")), Some(Notice::Over));
        assert_eq!(of("user", user("<local-command-stdout>Automatic continue cancelled. Your session will wait")), Some(Notice::Cancelled));
        let asked = "<local-command-stdout>Claude Code will continue automatically at 11:10pm. Keep this session open";
        assert!(matches!(of("user", user(asked)), Some(Notice::Scheduled { resets_at: Some(_), .. })));

        let reached = "Usage limit reached · set to continue automatically at 11:10pm";
        assert_eq!(of("user", user(reached)), None, "colado pelo usuário");
        assert_eq!(of("assistant", system(reached)), None);
        assert_eq!(of("system", system("Conversation compacted")), None);
        assert_eq!(of("system", system(&(reached.to_string() + &" ".repeat(MAX_LINE)))), None);
    }
}
