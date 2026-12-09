//! What Claude did, as the app shows it: the glow on a node it just made or
//! changed, and the bottom bar's list of its changes.

use crate::boards;
use crate::canvas::Canvas;
use crate::style::{Colors, Typography as _, len, space, text};
use crate::toolbar::menu_heading;
use brain_core::Activity;
use gpui::{Context, Div, IntoElement, ParentElement as _, Styled as _, div};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a fresh node glows at full strength.
pub const HOLD: Duration = Duration::from_secs(2);
/// How long the glow then takes to fade out.
pub const FADE: Duration = Duration::from_secs(1);
/// How long it glows when the user wants less motion: it then goes at once.
pub const HOLD_STILL: Duration = Duration::from_secs(3);

/// The rows the list shows.
pub const SHOWN: usize = 30;

/// How strongly a node marked fresh `age` ago glows, from 1 down to 0.
/// `None` once the mark is over.
pub fn glow(age: Duration, still: bool) -> Option<f32> {
    if still {
        return (age < HOLD_STILL).then_some(1.0);
    }
    if age < HOLD {
        Some(1.0)
    } else if age < HOLD + FADE {
        Some(1.0 - (age - HOLD).as_secs_f32() / FADE.as_secs_f32())
    } else {
        None
    }
}

/// How long a glow of that age keeps its strength: the time left to hold, or
/// `None` while it fades and every frame differs.
pub fn steady(age: Duration, still: bool) -> Option<Duration> {
    let hold = if still { HOLD_STILL } else { HOLD };
    hold.checked_sub(age).filter(|left| !left.is_zero())
}

/// What the bottom bar shows of Claude's activity.
pub struct Panel<'a> {
    /// The list's rows, newest first, while it is open.
    pub rows: Option<&'a [Activity]>,
    /// Something arrived since the list was last open.
    pub unseen: bool,
}

/// The list inside its popover: one row per change, which shows its nodes when pressed.
pub fn list(rows: &[Activity], c: &Colors, cx: &mut Context<Canvas>) -> Div {
    let list = div().flex().flex_col().p(len(space::XXS));
    if rows.is_empty() {
        return list.child(div().p(len(space::XS)).text_color(c.neutral_7).child("Nothing from Claude yet"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    list.child(menu_heading("From Claude", true, c)).children(rows.iter().map(|row| {
        let seq = row.seq;
        boards::item(("activity", seq as usize), c, cx, move |canvas, window, cx| canvas.show_activity(seq, window, cx))
            .child(div().flex_1().min_w_0().truncate().child(row.summary.clone()))
            .child(div().flex_none().ml(len(space::S)).text_style(text::XS).text_color(c.neutral_7).child(ago(row.at, now)))
            .into_any_element()
    }))
}

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// How long before `now` the moment `at` was, both in unix milliseconds.
pub fn ago(at: i64, now: i64) -> String {
    let minutes = (now - at).max(0) / MINUTE;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        1440..2880 => "Yesterday".to_owned(),
        _ => short_date(at.div_euclid(DAY)),
    }
}

/// The month and day, in UTC, of the day `days` after 1 January 1970.
fn short_date(days: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Days since 1 March 2000, the start of a 400-year cycle, so a leap day
    // ends its year.
    let days = days - 11_017;
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    format!("{} {day}", MONTHS[((month + 2) % 12) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_node_glows_fully_then_fades_then_is_over() {
        let at = |ms| glow(Duration::from_millis(ms), false);
        assert_eq!([at(0), at(1999), at(2500), at(2750), at(3000)], [Some(1.0), Some(1.0), Some(0.5), Some(0.25), None]);
    }

    #[test]
    fn with_less_motion_the_glow_holds_longer_and_goes_at_once() {
        let at = |ms| glow(Duration::from_millis(ms), true);
        assert_eq!([at(0), at(2500), at(2999), at(3000)], [Some(1.0), Some(1.0), Some(1.0), None]);
    }

    #[test]
    fn a_glow_is_steady_until_its_hold_ends() {
        let ms = Duration::from_millis;
        assert_eq!(steady(ms(500), false), Some(ms(1500)));
        assert_eq!(steady(ms(2000), false), None);
        assert_eq!(steady(ms(2400), false), None);
        assert_eq!(steady(ms(2400), true), Some(ms(600)));
    }

    #[test]
    fn times_read_as_now_minutes_hours_yesterday_then_a_date() {
        // 14 November 2023, 22:13:20 UTC.
        let at = 1_700_000_000_000;
        let after = |minutes: i64| ago(at, at + minutes * MINUTE);
        assert_eq!(
            [after(0), after(1), after(59), after(60), after(23 * 60 + 59), after(24 * 60), after(47 * 60), after(48 * 60)],
            ["now", "1m", "59m", "1h", "23h", "Yesterday", "Yesterday", "Nov 14"]
        );
        assert_eq!(ago(at, at - MINUTE), "now", "a clock that ran ahead");
    }

    #[test]
    fn dates_cross_months_years_and_leap_days() {
        let date = |days| short_date(days);
        assert_eq!([date(0), date(58), date(59), date(364), date(365)], ["Jan 1", "Feb 28", "Mar 1", "Dec 31", "Jan 1"]);
        // 2024 is a leap year: 19_782 is 29 February 2024.
        assert_eq!([date(19_782), date(19_783), date(20_088)], ["Feb 29", "Mar 1", "Dec 31"]);
    }
}
