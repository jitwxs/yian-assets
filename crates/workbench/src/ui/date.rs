//! 日期控件和 `NaiveDate` 之间的转换。所有选日期的地方都用这里，周一开头。

use chrono::{Datelike as _, NaiveDate};
use gpui_kit::component::{calendar::Date, date_picker::DatePickerState};
use gpui_kit::{App, AppContext as _, Entity, Window};

/// 新建一个日期控件的状态，选中 `date`（`None` 表示没选）。
pub(crate) fn date_state(
    window: &mut Window,
    cx: &mut App,
    date: Option<NaiveDate>,
) -> Entity<DatePickerState> {
    cx.new(|cx| {
        let mut state =
            DatePickerState::new(window, cx).first_day_of_week(jiff::civil::Weekday::Monday);
        if let Some(date) = date {
            state.set_date(Date::Single(Some(civil(date))), window, cx);
        }
        state
    })
}

/// 只能选到 `last` 为止的日期控件，之后的日子灰掉。
pub(crate) fn date_state_until(
    window: &mut Window,
    cx: &mut App,
    date: Option<NaiveDate>,
    last: NaiveDate,
) -> Entity<DatePickerState> {
    let last = civil(last);
    cx.new(|cx| {
        let mut state = DatePickerState::new(window, cx)
            .first_day_of_week(jiff::civil::Weekday::Monday)
            .disabled_matcher(move |day: &jiff::civil::Date| *day > last);
        if let Some(date) = date {
            state.set_date(Date::Single(Some(civil(date))), window, cx);
        }
        state
    })
}

/// 控件里选中的日期。
pub(crate) fn picked_date(state: &DatePickerState) -> Option<NaiveDate> {
    match state.date() {
        Date::Single(Some(date)) => {
            NaiveDate::from_ymd_opt(date.year().into(), date.month() as u32, date.day() as u32)
        }
        _ => None,
    }
}

fn civil(date: NaiveDate) -> jiff::civil::Date {
    jiff::civil::date(date.year() as i16, date.month() as i8, date.day() as i8)
}
