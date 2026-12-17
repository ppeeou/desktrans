use chrono::{NaiveDate, NaiveDateTime};

use crate::ports::Clock;

/// 언제 물어도 같은 시각을 돌려주는 가짜 시계.
pub struct FixedClock(pub NaiveDateTime);

impl FixedClock {
    /// 2026-12-17의 주어진 시각에 멈춰 있는 시계.
    pub fn at(hour: u32, minute: u32, second: u32) -> Self {
        let time = NaiveDate::from_ymd_opt(2026, 12, 17)
            .and_then(|date| date.and_hms_opt(hour, minute, second))
            .expect("테스트가 올바른 시각을 주어야 한다");
        Self(time)
    }
}

impl Clock for FixedClock {
    fn now(&self) -> NaiveDateTime {
        self.0
    }
}
