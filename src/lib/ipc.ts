// Rust 쪽과 주고받는 모든 통신을 이 파일에 모은다.
//
// 화면 컴포넌트는 Tauri API를 직접 부르지 않고 여기 함수만 쓴다.
// 명령·이벤트 이름이 한곳에 있어 Rust의 `commands.rs`와 맞추기 쉽고,
// 테스트에서는 이 모듈 하나만 가짜로 바꾸면 된다.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import type { LlmProvider, Settings } from "./settings";

/** 구독을 끝낼 때 호출하는 함수. */
export type Unsubscribe = () => void;

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

/** 설정이 올바르지 않으면 사용자에게 보여줄 한국어 메시지(문자열)로 실패한다. */
export function saveSettings(settings: Settings): Promise<void> {
  return invoke("save_settings", { settings });
}

export async function onSettingsChanged(
  handler: (settings: Settings) => void,
): Promise<Unsubscribe> {
  return listen<Settings>("settings-changed", (event) =>
    handler(event.payload),
  );
}

/** 소리가 어디서 왔는지. Rust의 `AudioOrigin`과 같다. */
export type AudioOrigin = "systemAudio" | "microphone";

export interface AudioLevel {
  origin: AudioOrigin;
  /** 0(무음) ~ 1(최대). */
  level: number;
}

/**
 * 저장된 설정에서 켜 둔 소스들의 입력 확인을 시작한다.
 * 시작하지 못하면 사용자에게 보여줄 한국어 메시지(문자열)로 실패한다.
 */
export function startInputCheck(): Promise<void> {
  return invoke("start_input_check");
}

export function stopInputCheck(): Promise<void> {
  return invoke("stop_input_check");
}

/** 입력 확인 중에 소스별 소리 크기가 1초에 10번쯤 전달된다. */
export async function onAudioLevel(
  handler: (level: AudioLevel) => void,
): Promise<Unsubscribe> {
  return listen<AudioLevel>("audio-level", (event) => handler(event.payload));
}

/** 설정 창이 닫혀서 입력 확인이 저절로 끝났을 때 불린다. */
export async function onInputCheckStopped(
  handler: () => void,
): Promise<Unsubscribe> {
  return listen("input-check-stopped", handler);
}

/** 지금 번역이 어떤 상태인지. Rust의 `ListeningStatus`와 같다. */
export type ListeningStatus =
  | { kind: "off" }
  | {
      kind: "downloadingModel";
      downloadedBytes: number;
      /** 전체 크기. 서버가 알려주지 않으면 `null`. */
      totalBytes: number | null;
    }
  | { kind: "loadingModel" }
  | { kind: "on" }
  /** 끈 뒤에 남은 소리를 처리하고 요약을 쓰는 중. */
  | { kind: "finishing" };

/** 받아쓴 발화 하나. */
export interface Utterance {
  /** 1부터 차례로 붙는 번호. */
  id: number;
  origin: AudioOrigin;
  text: string;
  /** 받아쓴 언어. 이 앱은 영어와 한국어만 다룬다. */
  language: "en" | "ko";
  /** 번역을 켜고 몇 ms 뒤에 이 말이 시작됐는지. */
  startedAfterMs: number;
}

/**
 * 번역을 켠다. 모델을 내려받아야 하면 오래 걸릴 수 있다. 진행 상황은 `onListeningStatus`로 온다.
 * 켜지 못하면 사용자에게 보여줄 한국어 메시지(문자열)로 실패한다.
 */
export function startListening(): Promise<void> {
  return invoke("start_listening");
}

export function stopListening(): Promise<void> {
  return invoke("stop_listening");
}

export function getListeningStatus(): Promise<ListeningStatus> {
  return invoke<ListeningStatus>("get_listening_status");
}

export async function onListeningStatus(
  handler: (status: ListeningStatus) => void,
): Promise<Unsubscribe> {
  return listen<ListeningStatus>("listening-status", (event) =>
    handler(event.payload),
  );
}

/**
 * 번역을 켜지 못했을 때 불린다. 트레이 메뉴에서 시작한 경우에도 이유를 알 수 있게 한다.
 */
export async function onListeningFailed(
  handler: (message: string) => void,
): Promise<Unsubscribe> {
  return listen<string>("listening-failed", (event) => handler(event.payload));
}

export async function onUtterance(
  handler: (utterance: Utterance) => void,
): Promise<Unsubscribe> {
  return listen<Utterance>("utterance", (event) => handler(event.payload));
}

/** 문장이 끝나서, 앞서 받은 절들을 한 문장으로 바꾸라는 알림. */
export interface MergedUtterances {
  /** `sentence`로 대체되는 발화들의 번호. */
  replacedIds: number[];
  /** 절들을 이은 문장 전체. 새 번호를 가지며, 문장 전체의 번역이 이 번호로 뒤따라온다. */
  sentence: Utterance;
}

export async function onUtterancesMerged(
  handler: (merged: MergedUtterances) => void,
): Promise<Unsubscribe> {
  return listen<MergedUtterances>("utterances-merged", (event) =>
    handler(event.payload),
  );
}

/** 말하는 중이라 아직 바뀔 수 있는 글. 확정되면 `onUtterance`로 다시 온다. */
export interface InterimText {
  origin: AudioOrigin;
  /** 빈 글이면 "지금은 확정을 기다리는 글이 없다"는 뜻이다. */
  text: string;
}

/** 같은 소스의 직전 글을 대신하는 새 글이 올 때마다 불린다. */
export async function onInterim(
  handler: (interim: InterimText) => void,
): Promise<Unsubscribe> {
  return listen<InterimText>("interim", (event) => handler(event.payload));
}

/** 발화 하나를 받아쓰지 못했을 때 불린다. 번역은 계속된다. */
export async function onTranscriptionFailed(
  handler: (message: string) => void,
): Promise<Unsubscribe> {
  return listen<{ message: string }>("transcription-failed", (event) =>
    handler(event.payload.message),
  );
}

/** 발화 하나의 번역. 만들어지는 동안 여러 번 오고, 올 때마다 그때까지의 번역 전체가 담겨 있다. */
export interface Translation {
  utteranceId: number;
  text: string;
  /** 이 발화의 번역이 끝났는지. */
  isFinal: boolean;
}

export async function onTranslation(
  handler: (translation: Translation) => void,
): Promise<Unsubscribe> {
  return listen<Translation>("translation", (event) => handler(event.payload));
}

/** 발화 하나를 번역하지 못했을 때 불린다. 다음 발화의 번역은 계속된다. */
export async function onTranslationFailed(
  handler: (message: string) => void,
): Promise<Unsubscribe> {
  return listen<{ message: string }>("translation-failed", (event) =>
    handler(event.payload.message),
  );
}

/**
 * 고를 수 있는 모델 이름들. Ollama는 `ollamaUrl`의 서버에 설치된 모델을 물어본다.
 * 서버에 연결할 수 없으면 사용자에게 보여줄 한국어 메시지(문자열)로 실패한다.
 */
export function listModels(
  provider: LlmProvider,
  ollamaUrl: string,
): Promise<string[]> {
  return invoke<string[]>("list_models", { provider, ollamaUrl });
}

/** Claude API 키가 저장되어 있는지. 키 자체는 화면으로 가져오지 않는다. */
export function hasClaudeApiKey(): Promise<boolean> {
  return invoke<boolean>("has_claude_api_key");
}

/** Claude API 키를 운영체제의 보안 저장소에 저장한다. 빈 문자열이면 지운다. */
export function setClaudeApiKey(key: string): Promise<void> {
  return invoke("set_claude_api_key", { key });
}

/** 끝난 회의의 결과. Rust의 `FinishedMeeting`과 같다. */
export type FinishedMeeting =
  /** 받아쓴 말이 없어서 아무것도 남기지 않았다. */
  | { kind: "nothingSaid" }
  | {
      kind: "saved";
      folderPath: string;
      title: string;
      /** `요약.md`의 내용. 요약하지 못했으면 `null`. */
      summary: string | null;
      /** 요약하지 못한 이유. 이 경우에도 회의록은 저장되어 있다. */
      summaryError: string | null;
    }
  /** 회의록을 저장하지 못했다. */
  | { kind: "failed"; message: string };

/** 가장 최근에 끝난 회의. 아직 없으면 `null`. */
export function getLastMeeting(): Promise<FinishedMeeting | null> {
  return invoke<FinishedMeeting | null>("get_last_meeting");
}

export async function onMeetingFinished(
  handler: (meeting: FinishedMeeting) => void,
): Promise<Unsubscribe> {
  return listen<FinishedMeeting>("meeting-finished", (event) =>
    handler(event.payload),
  );
}

/** 가장 최근에 끝난 회의의 폴더를 파일 탐색기에서 연다. */
export function openLastMeetingFolder(): Promise<void> {
  return invoke("open_last_meeting_folder");
}

/** 폴더 선택 창을 띄운다. 사용자가 취소하면 `null`. */
export function pickFolder(): Promise<string | null> {
  return open({ directory: true });
}

/** 이 화면이 떠 있는 창의 이름. `tauri.conf.json`의 `label`과 같다. */
export function currentWindowLabel(): string {
  return getCurrentWindow().label;
}

/** 지금 누르고 있는 마우스로 창을 끌어 옮기기 시작한다. */
export function startDraggingWindow(): Promise<void> {
  return getCurrentWindow().startDragging();
}
