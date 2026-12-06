use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate, Utc};

use crate::Need;

/// 缓存里某个品种已经取过的范围和时间。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cached {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub fetched_at: DateTime<Utc>,
    /// 这段是带着分红和拆股一起取的。旧缓存没有，需要整段重取一次。
    pub events: bool,
}

/// 实时报价和含今天的日线多久之后需要重新取。
pub const QUOTE_MAX_AGE: Duration = Duration::minutes(10);

/// 在需要的行情里挑出缓存满足不了的，只请求这些。
///
/// 已收盘的区间取过一次就不再请求；范围含今天的，缓存超过 10 分钟才重取。
pub fn plan(
    needs: Vec<Need>,
    cache: &HashMap<String, Cached>,
    now: DateTime<Utc>,
    today: NaiveDate,
    force: bool,
) -> Vec<Need> {
    needs
        .into_iter()
        .filter_map(|mut need| match cache.get(&need.symbol) {
            // 缺分红拆股的旧缓存：连同已有的范围一起重取，下次就齐了。
            Some(cached) if !cached.events => {
                need.from = need.from.min(cached.from);
                need.to = need.to.max(cached.to);
                Some(need)
            }
            None => Some(need),
            Some(cached) => {
                let missing_range = need.from < cached.from || need.to > cached.to;
                let stale = need.to >= today && now - cached.fetched_at > QUOTE_MAX_AGE;
                (force && need.to >= today || missing_range || stale).then_some(need)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    fn need(symbol: &str, from: &str, to: &str) -> Need {
        Need {
            symbol: symbol.to_owned(),
            from: day(from),
            to: day(to),
        }
    }

    fn cached(from: &str, to: &str, fetched_at: &str) -> Cached {
        Cached {
            from: day(from),
            to: day(to),
            fetched_at: at(fetched_at),
            events: true,
        }
    }

    const NOW: &str = "2026-12-05T12:00:00Z";

    #[test]
    fn unknown_symbols_are_fetched() {
        let jobs = plan(
            vec![need("A", "2026-01-01", "2026-11-30")],
            &HashMap::new(),
            at(NOW),
            day("2026-12-05"),
            false,
        );
        assert_eq!(jobs.len(), 1);
    }

    #[test]
    fn a_closed_range_that_is_cached_is_never_fetched_again() {
        let cache = HashMap::from([(
            "A".to_owned(),
            cached("2025-12-01", "2026-11-30", "2026-12-01T00:00:00Z"),
        )]);
        let jobs = plan(
            vec![need("A", "2026-01-01", "2026-11-30")],
            &cache,
            at(NOW),
            day("2026-12-05"),
            true,
        );
        assert!(
            jobs.is_empty(),
            "force only refreshes ranges that include today"
        );
    }

    #[test]
    fn a_range_extending_past_the_cache_is_fetched() {
        let cache = HashMap::from([("A".to_owned(), cached("2026-06-01", "2026-11-30", NOW))]);
        let earlier = plan(
            vec![need("A", "2026-01-01", "2026-11-30")],
            &cache,
            at(NOW),
            day("2026-12-05"),
            false,
        );
        let later = plan(
            vec![need("A", "2026-06-01", "2026-12-04")],
            &cache,
            at(NOW),
            day("2026-12-05"),
            false,
        );
        assert_eq!((earlier.len(), later.len()), (1, 1));
    }

    #[test]
    fn ranges_including_today_refresh_only_when_stale() {
        let today = day("2026-12-05");
        let fresh = HashMap::from([(
            "A".to_owned(),
            cached("2026-01-01", "2026-12-05", "2026-12-05T11:55:00Z"),
        )]);
        let stale = HashMap::from([(
            "A".to_owned(),
            cached("2026-01-01", "2026-12-05", "2026-12-05T11:30:00Z"),
        )]);
        let wanted = || vec![need("A", "2026-01-01", "2026-12-05")];
        assert!(plan(wanted(), &fresh, at(NOW), today, false).is_empty());
        assert_eq!(plan(wanted(), &stale, at(NOW), today, false).len(), 1);
        assert_eq!(
            plan(wanted(), &fresh, at(NOW), today, true).len(),
            1,
            "force refreshes live ranges"
        );
    }

    #[test]
    fn a_cache_without_corporate_events_is_fetched_again_in_full() {
        let mut old = cached("2021-01-01", "2026-12-04", "2026-12-05T11:55:00Z");
        old.events = false;
        let cache = HashMap::from([("A".to_owned(), old)]);
        let jobs = plan(
            vec![need("A", "2026-06-01", "2026-12-04")],
            &cache,
            at(NOW),
            day("2026-12-05"),
            false,
        );
        assert_eq!(jobs, vec![need("A", "2021-01-01", "2026-12-04")]);
    }
}
