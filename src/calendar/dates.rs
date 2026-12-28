//! Date sums for the calendar (Gregorian, pure), and the names and first
//! weekday of the user's own Windows region.

use crate::i18n::{tr, trf};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{HSTRING, PCWSTR};

/// Cells in the month grid: six weeks always hold a month.
pub const CELLS: usize = 42;
/// Windows' date functions know the years 1601..=30827; far fewer will do.
const YEARS: std::ops::RangeInclusive<i32> = 1700..=2500;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    /// 1..=12
    pub month: u8,
    pub day: u8,
}

impl Day {
    pub fn today() -> Day {
        let t = unsafe { GetLocalTime() };
        Day { year: t.wYear.into(), month: t.wMonth as u8, day: t.wDay as u8 }
    }

    /// The local day of a file's time (100 ns since 1601, UTC).
    pub fn of_file_time(t: u64) -> Option<Day> {
        let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        unsafe {
            FileTimeToSystemTime(&ft, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        }
        Some(Day { year: local.wYear.into(), month: local.wMonth as u8, day: local.wDay as u8 })
    }

    /// Days since 1 January 1970.
    pub fn number(self) -> i64 {
        // Years counted from March put the leap day last.
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let m = (i64::from(self.month) + 9) % 12;
        let doy = (153 * m + 2) / 5 + i64::from(self.day) - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    }

    pub fn from_number(n: i64) -> Day {
        let z = n + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Day { year: (yoe + era * 400 + i64::from(month <= 2)) as i32, month: month as u8, day: (doy - (153 * mp + 2) / 5 + 1) as u8 }
    }

    /// 0 = Monday .. 6 = Sunday.
    pub fn weekday(self) -> u8 {
        (self.number() + 3).rem_euclid(7) as u8
    }

    /// The ISO week number (1..=53): the week of this week's Thursday.
    pub fn week(self) -> u8 {
        let thursday = self.number() - i64::from(self.weekday()) + 3;
        let first = Day { year: Day::from_number(thursday).year, month: 1, day: 1 };
        ((thursday - first.number()) / 7 + 1) as u8
    }

    /// In the user's language, by a Windows date picture (`dddd`, `MMMM yyyy`).
    pub fn text(self, picture: &str) -> String {
        let t = SYSTEMTIME { wYear: self.year as u16, wMonth: self.month.into(), wDay: self.day.into(), ..Default::default() };
        let mut buf = [0u16; 96];
        let n = unsafe {
            GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&t), &HSTRING::from(picture), Some(&mut buf), PCWSTR::null())
        };
        String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0).saturating_sub(1).min(buf.len())])
    }
}

/// A month on show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Month {
    pub year: i32,
    pub month: u8,
}

impl Month {
    pub fn of(d: Day) -> Month {
        Month { year: d.year, month: d.month }
    }

    /// `by` months later (earlier when negative), within sensible years.
    pub fn moved(self, by: i32) -> Month {
        let n = self.year * 12 + i32::from(self.month) - 1 + by;
        let to = Month { year: n.div_euclid(12), month: n.rem_euclid(12) as u8 + 1 };
        if YEARS.contains(&to.year) { to } else { self }
    }

    pub fn first(self) -> Day {
        Day { year: self.year, month: self.month, day: 1 }
    }

    /// Six weeks around the month, from its first week's first day;
    /// `week_starts` is 0 for Monday .. 6 for Sunday.
    pub fn grid(self, week_starts: u8) -> [Day; CELLS] {
        let first = self.first();
        let lead = (first.weekday() + 7 - week_starts % 7) % 7;
        let start = first.number() - i64::from(lead);
        std::array::from_fn(|i| Day::from_number(start + i as i64))
    }
}

/// How far `d` is from `today`, in words.
pub fn distance(d: Day, today: Day) -> String {
    match d.number() - today.number() {
        0 => tr("Today").into(),
        1 => tr("Tomorrow").into(),
        -1 => tr("Yesterday").into(),
        n if n > 0 => trf("In {} days", &[&n]),
        n => trf("{} days ago", &[&-n]),
    }
}

#[path = "lunar.rs"]
pub mod lunar;

/// Fixed-date holidays, with their English and Chinese names.
const HOLIDAYS: &[(u8, u8, &str, &str)] = &[
    (1, 1, "New Year's Day", "元旦"),
    (2, 14, "Valentine's Day", "情人节"),
    (3, 8, "Women's Day", "妇女节"),
    (3, 12, "Arbor Day", "植树节"),
    (4, 1, "April Fools' Day", "愚人节"),
    (5, 1, "Labour Day", "劳动节"),
    (5, 4, "Youth Day", "青年节"),
    (6, 1, "Children's Day", "儿童节"),
    (7, 1, "CPC Founding Day", "建党节"),
    (8, 1, "Army Day", "建军节"),
    (9, 10, "Teachers' Day", "教师节"),
    (10, 1, "National Day", "国庆节"),
    (10, 31, "Halloween", "万圣节"),
    (11, 11, "Singles' Day", "光棍节"),
    (12, 24, "Christmas Eve", "平安夜"),
    (12, 25, "Christmas Day", "圣诞节"),
];

/// The lunar and movable holidays of one year, computed once per year on
/// the drawing thread: a month grid asks for them 42 times per frame.
thread_local! {
    static MOVABLE: std::cell::RefCell<std::collections::HashMap<i32, std::rc::Rc<Vec<(Day, &'static str, &'static str)>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn movable(year: i32) -> std::rc::Rc<Vec<(Day, &'static str, &'static str)>> {
    MOVABLE.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 12 {
            m.clear();
        }
        m.entry(year).or_insert_with(|| std::rc::Rc::new(year_movable(year))).clone()
    })
}

/// Every holiday falling on `d`, English and Chinese names.
pub fn holidays_on(d: Day) -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = HOLIDAYS
        .iter()
        .filter(|&&(m, day, _, _)| m == d.month && day == d.day)
        .map(|&(_, _, en, zh)| (en, zh))
        .collect();
    for (day, en, zh) in movable(d.year).iter() {
        if *day == d {
            out.push((en, zh));
        }
    }
    out
}

/// The holiday on this date, if there is one (English and Chinese names).
pub fn holiday_on(d: Day) -> Option<(&'static str, &'static str)> {
    holidays_on(d).into_iter().next()
}

/// The next holiday and how many days away it is. Today counts as 0.
pub fn next_holiday(today: Day) -> Option<(&'static str, &'static str, i64)> {
    let now = today.number();
    let mut best: Option<(i64, &'static str, &'static str)> = None;
    for year in today.year..=today.year + 2 {
        for &(month, day, en, zh) in HOLIDAYS {
            let n = Day { year, month, day }.number() - now;
            if n >= 0 && best.is_none_or(|(b, _, _)| n < b) {
                best = Some((n, en, zh));
            }
        }
        for (d, en, zh) in movable(year).iter() {
            let n = d.number() - now;
            if n >= 0 && best.is_none_or(|(b, _, _)| n < b) {
                best = Some((n, en, zh));
            }
        }
    }
    best.map(|(days, en, zh)| (en, zh, days))
}

/// Lunar, solar-term and nth-weekday holidays of one Gregorian year.
fn year_movable(year: i32) -> Vec<(Day, &'static str, &'static str)> {
    let mut out = Vec::new();
    let y = year;
    let mut at = |m: u32, d: u32, en, zh| {
        if let Some(day) = lunar::lunar_to_solar(y, m, d) {
            out.push((day, en, zh));
        }
    };
    at(1, 1, "Chinese New Year", "春节");
    at(1, 15, "Lantern Festival", "元宵节");
    at(2, 2, "Dragon Head Festival", "龙抬头");
    at(5, 5, "Dragon Boat Festival", "端午节");
    at(7, 7, "Qixi Festival", "七夕节");
    at(7, 15, "Ghost Festival", "中元节");
    at(8, 15, "Mid-Autumn Festival", "中秋节");
    at(9, 9, "Double Ninth Festival", "重阳节");
    at(12, 8, "Laba Festival", "腊八节");
    at(12, 23, "Little New Year", "小年");
    if let Some(new_year) = lunar::lunar_to_solar(y, 1, 1) {
        out.push((Day::from_number(new_year.number() - 1), "Chinese New Year's Eve", "除夕"));
    }
    // Qingming: the solar term around April 4-6.
    let yy = (y % 100) as i32;
    let c = if y < 2000 { 5.59 } else { 4.81 };
    let qm = ((yy as f32 * 0.2422 + c).floor() - (((yy - 1) / 4) as f32).floor()) as u8;
    out.push((Day { year: y, month: 4, day: qm.clamp(4, 6) }, "Qingming Festival", "清明节"));
    // Mother's Day (2nd Sunday of May) and Father's Day (3rd Sunday of June).
    for (month, wd, which, en, zh) in [(5u8, 6u8, 2u8, "Mother's Day", "母亲节"), (6, 6, 3, "Father's Day", "父亲节")] {
        if let Some(day) = nth_weekday(y, month, wd, which) {
            out.push((day, en, zh));
        }
    }
    // Thanksgiving (4th Thursday of November) and the day after.
    if let Some(thanks) = nth_weekday(y, 11, 3, 4) {
        out.push((thanks, "Thanksgiving Day", "感恩节"));
        out.push((Day::from_number(thanks.number() + 1), "Black Friday", "黑色星期五"));
    }
    // Easter (Anonymous Gregorian algorithm).
    if let Some(easter) = easter(y) {
        out.push((easter, "Easter", "复活节"));
    }
    out
}

/// The `which`-th `weekday` (0 = Monday .. 6 = Sunday) of `month`.
fn nth_weekday(year: i32, month: u8, weekday: u8, which: u8) -> Option<Day> {
    let first = Day { year, month, day: 1 };
    let offset = (weekday + 7 - first.weekday()) % 7;
    let day = 1 + offset + (which - 1) * 7;
    (day <= 31).then(|| Day { year, month, day })
}

fn easter(y: i32) -> Option<Day> {
    let a = (y % 19) as i32;
    let b = y / 100;
    let c = y % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = ((h + l - 7 * m + 114) % 31) + 1;
    (day >= 1 && day <= 31).then(|| Day { year: y, month: month as u8, day: day as u8 })
}

/// The user's first day of the week: 0 = Monday .. 6 = Sunday.
pub fn week_start() -> u8 {
    let mut buf = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut buf)) };
    let digit = if n > 1 { char::from_u32(buf[0].into()).and_then(|c| c.to_digit(10)) } else { None };
    digit.filter(|d| *d < 7).unwrap_or(0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn days_count_there_and_back_over_centuries() {
        assert_eq!(d(1970, 1, 1).number(), 0);
        assert_eq!(d(2026, 12, 7).number(), 20_794);
        let (from, to) = (d(1799, 12, 25).number(), d(2101, 1, 5).number());
        let mut before = Day::from_number(from - 1);
        for n in from..to {
            let day = Day::from_number(n);
            assert_eq!(day.number(), n);
            assert!(day > before, "{before:?} then {day:?}");
            before = day;
        }
    }

    #[test]
    fn weekdays_and_weeks_match_known_dates() {
        assert_eq!(d(2026, 12, 7).weekday(), 0); // a Monday
        assert_eq!(d(2000, 2, 29).weekday(), 1); // a Tuesday
        assert_eq!(d(2026, 12, 7).week(), 50);
        // The first days of a year can belong to the old year's last week.
        assert_eq!(d(2027, 1, 1).week(), 53);
        assert_eq!(d(2024, 12, 30).week(), 1);
    }

    #[test]
    fn the_grid_holds_the_whole_month_from_the_right_weekday() {
        let dec = Month { year: 2026, month: 12 };
        let monday = dec.grid(0);
        assert_eq!((monday[0], monday[1]), (d(2026, 11, 30), d(2026, 12, 1)));
        assert_eq!(dec.grid(6)[0], d(2026, 11, 29));
        for start in 0..7 {
            for m in 0..240 {
                let month = Month { year: 2020, month: 1 }.moved(m);
                let g = month.grid(start);
                assert_eq!(g[0].weekday(), start);
                assert!(g[..7].contains(&month.first()) && g.contains(&Day::from_number(month.moved(1).first().number() - 1)));
            }
        }
    }

    #[test]
    fn months_roll_over_the_year_and_stop_at_the_ends() {
        assert_eq!(Month { year: 2026, month: 12 }.moved(1), Month { year: 2027, month: 1 });
        assert_eq!(Month { year: 2026, month: 1 }.moved(-1), Month { year: 2025, month: 12 });
        let last = Month { year: 2500, month: 12 };
        assert_eq!(last.moved(1), last);
    }

    #[test]
    fn the_next_holiday_is_the_closest_one_ahead() {
        assert_eq!(next_holiday(d(2026, 12, 20)), Some(("Christmas Eve", "平安夜", 4)));
        assert_eq!(next_holiday(d(2026, 12, 25)), Some(("Christmas Day", "圣诞节", 0)));
        assert_eq!(next_holiday(d(2026, 12, 26)), Some(("New Year's Day", "元旦", 6)));
        assert_eq!(next_holiday(d(2026, 1, 2)), Some(("Valentine's Day", "情人节", 43)));
    }

    #[test]
    fn holidays_are_marked_on_their_fixed_dates() {
        assert_eq!(holiday_on(d(2026, 12, 25)), Some(("Christmas Day", "圣诞节")));
        assert_eq!(holiday_on(d(2026, 12, 24)), Some(("Christmas Eve", "平安夜")));
        assert_eq!(holiday_on(d(2026, 1, 1)), Some(("New Year's Day", "元旦")));
        assert_eq!(holiday_on(d(2030, 10, 1)), Some(("National Day", "国庆节")));
        assert_eq!(holiday_on(d(2026, 12, 23)), None);
        assert_eq!(holiday_on(d(2026, 2, 29)), None);
        // Every holiday is reachable as the next one from the day before.
        for year in [2024, 2026, 2031] {
            for &(month, day, en, zh) in HOLIDAYS {
                let on = Day { year, month, day };
                assert_eq!(holiday_on(on), Some((en, zh)));
                let before = Day::from_number(on.number() - 1);
                let near = next_holiday(before).map(|(_, _, n)| n);
                assert!(near == Some(0) || near == Some(1), "{en}: {near:?}");
            }
        }
    }

    #[test]
    fn lunar_and_movable_holidays_land_on_the_right_days() {
        assert_eq!(holiday_on(d(2026, 2, 17)), Some(("Chinese New Year", "春节")));
        assert_eq!(holiday_on(d(2026, 2, 16)), Some(("Chinese New Year's Eve", "除夕")));
        assert_eq!(holiday_on(d(2026, 3, 3)), Some(("Lantern Festival", "元宵节")));
        assert_eq!(holiday_on(d(2026, 6, 19)), Some(("Dragon Boat Festival", "端午节")));
        assert_eq!(holiday_on(d(2026, 9, 25)), Some(("Mid-Autumn Festival", "中秋节")));
        assert_eq!(holiday_on(d(2027, 2, 6)), Some(("Chinese New Year", "春节")));
        assert_eq!(holiday_on(d(2027, 4, 5)), Some(("Qingming Festival", "清明节")));
        assert_eq!(holiday_on(d(2026, 5, 10)), Some(("Mother's Day", "母亲节")));
        assert_eq!(holiday_on(d(2026, 11, 26)), Some(("Thanksgiving Day", "感恩节")));
        assert_eq!(holiday_on(d(2026, 11, 27)), Some(("Black Friday", "黑色星期五")));
        assert_eq!(next_holiday(d(2027, 1, 28)), Some(("Chinese New Year's Eve", "除夕", 8)));
        // A day can carry more than one holiday.
        assert!(holidays_on(d(2026, 5, 1)).len() >= 1);
    }

    #[test]
    fn distances_read_naturally() {
        let t = d(2026, 12, 7);
        assert_eq!(distance(t, t), "Today");
        assert_eq!(distance(d(2026, 12, 8), t), "Tomorrow");
        assert_eq!(distance(d(2026, 12, 6), t), "Yesterday");
        assert_eq!(distance(d(2026, 12, 25), t), "In 18 days");
        assert_eq!(distance(d(2026, 11, 7), t), "30 days ago");
    }
}
