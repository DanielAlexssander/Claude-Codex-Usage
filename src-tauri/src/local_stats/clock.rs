//! Hora local de um instante sem perguntar o fuso ao sistema a cada registro (a conversão custa caro).

use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone};
use std::collections::HashMap;

/// Os fusos só mudam (horário de verão) em múltiplos de 15 min: dentro de um bloco o desvio é o mesmo.
const BLOCK_SECS: i64 = 900;

/// Vale por um `compute`: uma troca de fuso aparece no seguinte.
pub(super) struct LocalClock<F = fn(&NaiveDateTime) -> FixedOffset> {
    offsets: HashMap<i64, FixedOffset>,
    offset_of: F,
}

fn system_offset(utc: &NaiveDateTime) -> FixedOffset {
    Local.offset_from_utc_datetime(utc)
}

impl Default for LocalClock {
    fn default() -> Self {
        Self::with(system_offset)
    }
}

impl<F: Fn(&NaiveDateTime) -> FixedOffset> LocalClock<F> {
    fn with(offset_of: F) -> Self {
        Self { offsets: HashMap::new(), offset_of }
    }

    pub(super) fn at(&mut self, ts: i64) -> Option<NaiveDateTime> {
        let utc = DateTime::from_timestamp(ts, 0)?.naive_utc();
        let offset = self.offsets.entry(ts.div_euclid(BLOCK_SECS)).or_insert_with(|| (self.offset_of)(&utc));
        Some(utc + *offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_system_conversion_through_a_whole_year() {
        let mut clock = LocalClock::default();
        let start = chrono::Utc::now().timestamp() - 400 * 86_400;
        // passo de 37 min 1 s: passa por todas as posições dentro do quarto de hora
        for ts in (start..start + 420 * 86_400).step_by(2221) {
            for ts in [ts, ts + 1] {
                let want = Local.timestamp_opt(ts, 0).single().map(|d| d.naive_local());
                assert_eq!(clock.at(ts), want, "ts {ts}");
            }
        }
        assert_eq!(clock.at(i64::MAX), None);
    }

    #[test]
    fn follows_an_offset_change_in_the_middle_of_an_hour() {
        // troca inventada às xx:15: vale mesmo numa máquina em UTC
        const CHANGE: i64 = 3600 * 475_000 + 900;
        let (before, after) = (FixedOffset::west_opt(3 * 3600).unwrap(), FixedOffset::west_opt(2 * 3600).unwrap());
        let mut clock = LocalClock::with(|utc: &NaiveDateTime| if utc.and_utc().timestamp() < CHANGE { before } else { after });
        for ts in [CHANGE - 900, CHANGE - 1, CHANGE, CHANGE + 900, CHANGE - 1] {
            let offset = if ts < CHANGE { before } else { after };
            let want = DateTime::from_timestamp(ts, 0).unwrap().naive_utc() + offset;
            assert_eq!(clock.at(ts), Some(want), "ts {ts}");
        }
    }
}
