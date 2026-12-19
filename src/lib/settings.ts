// 사용자 설정의 모양.
//
// Rust의 `desktrans_core::settings::Settings`를 그대로 옮긴 것이다.
// 한쪽을 바꾸면 다른 쪽도 같이 바꿔야 한다.

export type WhisperModel = "base" | "small" | "large-v3-turbo";

/** 고를 수 있는 모든 음성 인식 모델. 가벼운 것부터. */
export const WHISPER_MODELS: WhisperModel[] = [
  "base",
  "small",
  "large-v3-turbo",
];

export interface AudioSettings {
  /** PC에서 나오는 소리(회의 상대방, 영상). */
  captureSystemAudio: boolean;
  /** 마이크로 들어오는 내 목소리. */
  captureMicrophone: boolean;
  /**
   * 스피커 소리를 마이크가 다시 잡은 것으로 보이는 발화를 버릴지.
   * 켜 두면 같은 말이 두 번 기록되지 않지만, 상대방과 겹쳐 말한 내 말도 빠질 수 있다.
   */
  skipMicrophoneEcho: boolean;
}

export interface OverlaySettings {
  fontSizePx: number;
  /** 자막 배경의 불투명도. 0(투명) ~ 1(불투명). */
  backgroundOpacity: number;
}

/** 언어 모델 서비스. `claude`는 인터넷과 API 키가 필요하고, `ollama`는 이 PC에서 돈다. */
export type LlmProvider = "claude" | "ollama";

/** 어느 서비스의 어떤 모델을 쓸지. */
export interface LlmChoice {
  provider: LlmProvider;
  /** 서비스가 쓰는 모델 이름. 예: `claude-opus-5-5`, `qwen3:8b`. */
  model: string;
}

export interface Settings {
  audio: AudioSettings;
  whisperModel: WhisperModel;
  /** 음성 인식 모델을 내려받을 곳. 비어 있으면 기본 배포처(Hugging Face)에서 받는다. */
  whisperDownloadUrl: string;
  /** 영어 발화를 한국어로 옮길 모델. */
  translation: LlmChoice;
  /** 회의가 끝난 뒤 요약을 쓸 모델. */
  summary: LlmChoice;
  /** Claude API 주소. 비어 있으면 Anthropic에 직접 연결한다. */
  claudeBaseUrl: string;
  /** Ollama 서버 주소. */
  ollamaUrl: string;
  /** 회의 폴더가 만들어질 위치. `null`이면 `문서/desktrans`. */
  outputDir: string | null;
  overlay: OverlaySettings;
}

/** Rust의 `FONT_SIZE_RANGE_PX`와 같은 값. */
export const FONT_SIZE_RANGE_PX = { min: 12, max: 72 };
