// 자막 창이 보여줄 내용을, 들어오는 이벤트로부터 계산한다.
//
// 순수 함수라서 Tauri나 화면 없이 테스트할 수 있다.
// 이벤트를 실제로 받아 이 함수에 넣는 일은 `overlay/useOverlay.ts`가 한다.

import type { AudioOrigin, ListeningStatus, Utterance } from "../lib/ipc";

/** 화면에 남겨 둘 자막 수. 오래된 것부터 사라진다. */
export const MAX_CAPTIONS = 3;

export interface Caption {
  id: number;
  origin: AudioOrigin;
  /** 들린 그대로의 원문. */
  original: string;
  /** 한국어 번역. 번역하지 않는 발화이거나 아직 번역 전이면 `null`. */
  translation: string | null;
}

export interface OverlayState {
  status: ListeningStatus;
  /** 오래된 것부터 차례로. */
  captions: Caption[];
  /** 사용자에게 보여줄 문제. 없으면 `null`. */
  error: string | null;
}

export type OverlayEvent =
  | { type: "statusChanged"; status: ListeningStatus }
  | { type: "utteranceHeard"; utterance: Utterance }
  /** `text`는 그 발화의 번역 중 지금까지 나온 전체다. */
  | { type: "translationUpdated"; utteranceId: number; text: string }
  | { type: "failed"; message: string };

export const initialOverlayState: OverlayState = {
  status: { kind: "off" },
  captions: [],
  error: null,
};

export function overlayReducer(
  state: OverlayState,
  event: OverlayEvent,
): OverlayState {
  switch (event.type) {
    case "statusChanged": {
      const isStartingFresh =
        state.status.kind === "off" && event.status.kind !== "off";
      return {
        status: event.status,
        // 새로 켜면 지난 회의의 자막과 오류를 지운다.
        captions: isStartingFresh ? [] : state.captions,
        error: isStartingFresh ? null : state.error,
      };
    }
    case "utteranceHeard": {
      const caption: Caption = {
        id: event.utterance.id,
        origin: event.utterance.origin,
        original: event.utterance.text,
        translation: null,
      };
      return {
        ...state,
        captions: [...state.captions, caption].slice(-MAX_CAPTIONS),
        // 다시 잘 들리기 시작했으니 지난 오류는 치운다.
        error: null,
      };
    }
    case "translationUpdated":
      return {
        ...state,
        // 이미 화면에서 밀려난 발화의 번역이면 바뀌는 것이 없다.
        captions: state.captions.map((caption) =>
          caption.id === event.utteranceId
            ? { ...caption, translation: event.text }
            : caption,
        ),
      };
    case "failed":
      return { ...state, error: event.message };
  }
}
