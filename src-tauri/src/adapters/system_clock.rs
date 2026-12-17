//! 컴퓨터의 시계를 읽는 어댑터.

use chrono::{Local, NaiveDateTime};
use desktrans_core::ports::Clock;

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> NaiveDateTime {
        Local::now().naive_local()
    }
}
