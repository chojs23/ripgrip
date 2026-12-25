//! Counts the days of the calendar.

/// Days since the start of the calendar. Years begin in March here, so that the day that
/// comes and goes is the last one.
pub const fn days(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let leaps = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    year * 365 + leaps + (month * 153 + 2) / 5 + day
}

/// The year, month and day that [`days`] has counted.
pub fn date(day: i64) -> (i64, i64, i64) {
    // An average year is a little longer than 365 days, so this is the year or one next to it.
    let near = day.div_euclid(365) - day.div_euclid(365 * 1460);
    let year = (near - 1..=near + 1).rev().find(|year| days(*year, 1, 1) <= day).unwrap_or(near);
    let month = (1..=12).rev().find(|month| days(year, *month, 1) <= day).unwrap_or(1);
    (year, month, day - days(year, month, 1) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_date_of_every_day() {
        for day in days(1, 1, 1)..days(3000, 1, 1) {
            let (year, month, of_month) = date(day);
            assert_eq!(days(year, month, of_month), day);
            assert!((1..=31).contains(&of_month), "{year}-{month}-{of_month}");
        }
        assert_eq!(date(days(2024, 2, 28) + 1), (2024, 2, 29));
    }
}
