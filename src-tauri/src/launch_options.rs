//! 앱을 실행할 때 명령줄로 주는 옵션.
//!
//! 모두 개발·검증용이다. 함께 쓰면 손대지 않고 회의 하나를 처음부터 끝까지 재현할 수 있다.
//! - `--input-wav <파일>`: 마이크·시스템 오디오 대신 WAV 파일을 재생 속도에 맞춰 흘려 넣는다.
//!   장치나 권한 없이, 매번 같은 입력을 쓸 수 있다.
//! - `--listen`: 실행하자마자 번역을 켠다.
//! - `--stop-after <초>`: `--listen`으로 켠 번역을 그 시간 뒤에 끈다(요약까지 진행된다).
//! - `--settings`: 실행하자마자 설정 창을 연다. 트레이 메뉴를 누르지 않고 설정 화면을 확인한다.

use std::path::PathBuf;
use std::time::Duration;

const INPUT_WAV_FLAG: &str = "--input-wav";
const LISTEN_FLAG: &str = "--listen";
const STOP_AFTER_FLAG: &str = "--stop-after";
const SETTINGS_FLAG: &str = "--settings";

#[derive(Debug, Default, PartialEq)]
pub struct LaunchOptions {
    pub input_wav: Option<PathBuf>,
    pub listen_on_launch: bool,
    pub stop_after: Option<Duration>,
    pub show_settings_on_launch: bool,
}

impl LaunchOptions {
    /// 명령줄 인자에서 옵션을 읽는다. 모르는 인자와 잘못된 값은 무시한다.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut args = args.into_iter();
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                INPUT_WAV_FLAG => options.input_wav = args.next().map(PathBuf::from),
                LISTEN_FLAG => options.listen_on_launch = true,
                SETTINGS_FLAG => options.show_settings_on_launch = true,
                STOP_AFTER_FLAG => {
                    options.stop_after = args
                        .next()
                        .and_then(|seconds| seconds.parse().ok())
                        .map(Duration::from_secs);
                }
                _ => {}
            }
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> LaunchOptions {
        LaunchOptions::from_args(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn without_flags_nothing_is_set() {
        assert_eq!(parse(&["desktrans"]), LaunchOptions::default());
    }

    #[test]
    fn reads_the_wav_path_after_the_flag() {
        let options = parse(&["desktrans", "--input-wav", "fixtures/meeting.wav"]);

        assert_eq!(
            options.input_wav,
            Some(PathBuf::from("fixtures/meeting.wav"))
        );
    }

    #[test]
    fn a_flag_without_a_path_is_ignored() {
        assert_eq!(parse(&["desktrans", "--input-wav"]).input_wav, None);
    }

    #[test]
    fn the_listen_flag_turns_translation_on_at_launch() {
        assert!(parse(&["desktrans", "--listen"]).listen_on_launch);
        assert!(!parse(&["desktrans"]).listen_on_launch);
    }

    #[test]
    fn the_settings_flag_opens_the_settings_window_at_launch() {
        assert!(parse(&["desktrans", "--settings"]).show_settings_on_launch);
        assert!(!parse(&["desktrans"]).show_settings_on_launch);
    }

    #[test]
    fn stop_after_takes_a_number_of_seconds() {
        let options = parse(&["desktrans", "--listen", "--stop-after", "20"]);

        assert_eq!(options.stop_after, Some(Duration::from_secs(20)));
        assert_eq!(
            parse(&["desktrans", "--stop-after", "soon"]).stop_after,
            None
        );
    }

    #[test]
    fn unknown_arguments_are_ignored() {
        let options = parse(&["desktrans", "--verbose", "--input-wav", "a.wav", "extra"]);

        assert_eq!(options.input_wav, Some(PathBuf::from("a.wav")));
    }
}
