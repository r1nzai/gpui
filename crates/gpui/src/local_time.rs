/// The date and time on the user's clock, in their time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalTime {
    /// The year.
    pub year: i32,
    /// 1 for January.
    pub month: u32,
    /// 1 for the first of the month.
    pub day: u32,
    /// 0 to 23.
    pub hour: u32,
    /// 0 to 59.
    pub minute: u32,
    /// 0 to 59.
    pub second: u32,
}

impl LocalTime {
    /// What the clock says now.
    pub fn now() -> Self {
        let now = jiff::ZonedDateTime::now();
        Self {
            year: now.year().into(),
            month: now.month() as u32,
            day: now.day() as u32,
            hour: now.hour() as u32,
            minute: now.minute() as u32,
            second: now.second() as u32,
        }
    }
}
