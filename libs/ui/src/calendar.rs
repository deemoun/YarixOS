//! Gregorian month layout shared by the panel and Calendar.

/// Civil date from days since 1970-01-01 (proleptic Gregorian): (year, month 1..=12, day).
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// Monday-first column headings.
pub const WEEK: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
/// Month names in calendar order.
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// One Gregorian month in a Monday-first calendar.
pub struct Month {
    /// Local day number of the first day, relative to the Unix epoch.
    pub first: i64,
    /// Gregorian year.
    pub year: i64,
    /// Month number from one through twelve.
    pub number: u32,
    /// Number of days in this month.
    pub length: u32,
}

impl Month {
    /// Construct the month containing the given local day.
    pub fn containing(days: i64) -> Self {
        let (year, number, day) = civil(days);
        let first = days - i64::from(day - 1);
        let (_, _, next_day) = civil(first + 31);
        let length = 32 - next_day;
        Self {
            first,
            year,
            number,
            length,
        }
    }

    /// Day of the month in a zero-based grid cell, or None for a blank cell.
    pub fn cell(&self, index: usize) -> Option<u32> {
        let day = index as i64 + 1 - (self.first + 3).rem_euclid(7);
        (1..=i64::from(self.length))
            .contains(&day)
            .then_some(day as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn february_and_six_row_months() {
        // February 2024 began on Thursday, with a leap day four weeks later.
        let feb = Month::containing(19_782);
        assert_eq!((feb.year, feb.number, feb.length), (2024, 2, 29));
        assert_eq!((feb.cell(2), feb.cell(3), feb.cell(31), feb.cell(32)), (None, Some(1), Some(29), None));
        // September 2024 began on Sunday and ended in the sixth row.
        let sep = Month::containing(19_967);
        assert_eq!((sep.cell(6), sep.cell(35), sep.cell(36)), (Some(1), Some(30), None));
    }
}
