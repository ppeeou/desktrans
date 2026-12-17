//! 번역의 켜짐/꺼짐 상태.
//!
//! 켜는 데도 끄는 데도 시간이 걸린다(켤 때는 모델을 읽고, 끌 때는 요약을 쓴다).
//! 그 사이 사용자가 버튼을 다시 누를 수 있으므로 "켜는 중"과 "끄는 중"을 따로 구분한다.
//!
//! ```text
//!   꺼짐 ──켜기 시작──▶ 켜는 중 ──준비 완료──▶ 켜짐 ──끄기 시작──▶ 끄는 중
//!    ▲                    │                                          │
//!    └──준비 실패 / 끄기───┴──────────────────정리 완료───────────────┘
//! ```
//!
//! 켜져 있는 동안 무엇을 쥐고 있을지(`T`)는 이 타입이 알 필요가 없다.
//! 앱에서는 진행 중인 회의이고, 테스트에서는 아무 값이나 넣는다.

use std::sync::{Mutex, MutexGuard};

pub struct ListeningSwitch<T> {
    state: Mutex<State<T>>,
}

enum State<T> {
    Off,
    TurningOn,
    On(T),
    TurningOff,
}

impl<T> Default for ListeningSwitch<T> {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::Off),
        }
    }
}

impl<T> ListeningSwitch<T> {
    /// 켜기를 시작한다고 알린다. 꺼져 있을 때만 `true`를 돌려준다.
    /// 켜져 있거나, 켜는 중이거나, 끄는 중이면 `false`를 돌려주고 아무것도 하지 않는다.
    pub fn begin_turning_on(&self) -> bool {
        let mut state = self.lock();
        if !matches!(*state, State::Off) {
            return false;
        }
        *state = State::TurningOn;
        true
    }

    /// 준비가 끝나 켜졌다고 알리고, 켜져 있는 동안 쥐고 있을 값을 맡긴다.
    ///
    /// 준비하는 동안 사용자가 꺼 버렸다면 값을 받지 않고 그대로 돌려준다.
    /// 호출한 쪽이 그것을 정리해야 한다.
    pub fn turned_on(&self, live: T) -> Result<(), T> {
        let mut state = self.lock();
        if matches!(*state, State::TurningOn) {
            *state = State::On(live);
            Ok(())
        } else {
            Err(live)
        }
    }

    /// 켜는 데 실패했다고 알린다.
    pub fn failed_to_turn_on(&self) {
        let mut state = self.lock();
        if matches!(*state, State::TurningOn) {
            *state = State::Off;
        }
    }

    /// 끄기를 시작한다.
    ///
    /// 켜져 있었다면 맡아 둔 값을 돌려준다. 호출한 쪽이 그것을 정리한 뒤 `turned_off`를 불러야 한다.
    /// 켜는 중이었다면 켜기를 취소하고 곧바로 꺼진 상태가 된다(정리할 것이 없으므로 `None`).
    pub fn begin_turning_off(&self) -> Option<T> {
        let mut state = self.lock();
        match std::mem::replace(&mut *state, State::Off) {
            State::On(live) => {
                *state = State::TurningOff;
                Some(live)
            }
            State::TurningOff => {
                *state = State::TurningOff;
                None
            }
            State::TurningOn | State::Off => None,
        }
    }

    /// 정리가 끝나 완전히 꺼졌다고 알린다.
    pub fn turned_off(&self) {
        let mut state = self.lock();
        if matches!(*state, State::TurningOff) {
            *state = State::Off;
        }
    }

    pub fn is_off(&self) -> bool {
        matches!(*self.lock(), State::Off)
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // 잠금을 쥔 스레드가 패닉했더라도 상태 값 자체는 멀쩡하므로 그대로 쓴다.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 켜져 있는 동안 쥐고 있을 값의 자리에 넣는 아무 값.
    const MEETING: &str = "회의";

    fn switch_that_is_on() -> ListeningSwitch<&'static str> {
        let switch = ListeningSwitch::default();
        switch.begin_turning_on();
        switch.turned_on(MEETING).unwrap();
        switch
    }

    #[test]
    fn starts_off() {
        assert!(ListeningSwitch::<&str>::default().is_off());
    }

    #[test]
    fn turning_on_twice_is_refused_the_second_time() {
        let switch = ListeningSwitch::<&str>::default();

        assert!(switch.begin_turning_on());
        assert!(!switch.begin_turning_on());
        assert!(!switch.is_off());
    }

    #[test]
    fn turning_off_hands_back_what_was_kept_while_on() {
        let switch = switch_that_is_on();

        assert_eq!(switch.begin_turning_off(), Some(MEETING));
    }

    #[test]
    fn it_cannot_be_turned_on_again_until_turning_off_has_finished() {
        let switch = switch_that_is_on();
        switch.begin_turning_off();

        assert!(!switch.begin_turning_on());
        // 끄는 중에 끄기를 또 눌러도 정리할 것은 이미 넘겨줬다.
        assert_eq!(switch.begin_turning_off(), None);
        assert!(!switch.begin_turning_on());

        switch.turned_off();
        assert!(switch.begin_turning_on());
    }

    #[test]
    fn turning_off_while_still_turning_on_cancels_it() {
        let switch = ListeningSwitch::default();
        switch.begin_turning_on();

        assert_eq!(switch.begin_turning_off(), None);

        // 준비가 뒤늦게 끝나도 켜지지 않고, 값은 정리하라고 돌려준다.
        assert_eq!(switch.turned_on(MEETING), Err(MEETING));
        assert!(switch.is_off());
    }

    #[test]
    fn a_failed_start_goes_back_to_off_so_it_can_be_retried() {
        let switch = ListeningSwitch::<&str>::default();
        switch.begin_turning_on();

        switch.failed_to_turn_on();

        assert!(switch.begin_turning_on());
    }

    #[test]
    fn turning_off_when_already_off_does_nothing() {
        let switch = ListeningSwitch::<&str>::default();

        assert_eq!(switch.begin_turning_off(), None);
        assert!(switch.is_off());
    }
}
