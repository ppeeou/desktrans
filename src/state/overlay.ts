// 자막 창이 보여줄 내용을, 들어오는 이벤트로부터 계산한다.
//
// 순수 함수라서 Tauri나 화면 없이 테스트할 수 있다.
// 이벤트를 실제로 받아 이 함수에 넣는 일은 `overlay/useOverlay.ts`가 한다.

import type { AudioOrigin, ListeningStatus, Utterance } from "../lib/ipc";

/** 화면에 남겨 둘 자막 수. 오래된 것부터 사라진다. */
export const MAX_CAPTIONS = 3;

/** 확정된 자막 하나. 원문은 더 바뀌지 않는다. */
export interface Caption {
  id: number;
  origin: AudioOrigin;
  /** 들린 그대로의 원문. */
  original: string;
  /** 한국어 번역. 번역하지 않는 발화이거나 아직 번역 전이면 `null`. */
  translation: string | null;
}

/** 사용자에게 알릴 문제. 무엇에 관한 문제인지에 따라 언제 지울지가 달라진다. */
export interface Problem {
  /** `listening`: 켜기·받아쓰기의 문제. `translation`: 번역의 문제. */
  about: "listening" | "translation";
  message: string;
}

export interface OverlayState {
  status: ListeningStatus;
  /** 오래된 것부터 차례로. */
  captions: Caption[];
  /** 소스별로, 말하는 중이라 아직 바뀔 수 있는 글. 확정되면 `captions`로 옮겨 간다. */
  interim: Partial<Record<AudioOrigin, string>>;
  problem: Problem | null;
  /** 받아쓰기가 소리를 따라가지 못해 자막이 늦어지고 있는지. */
  isFallingBehind: boolean;
}

export type OverlayEvent =
  | { type: "statusChanged"; status: ListeningStatus }
  | { type: "utteranceHeard"; utterance: Utterance }
  /** 문장이 끝나서 `replacedIds`의 자막들을 `sentence` 하나로 바꾼다. */
  | { type: "utterancesMerged"; replacedIds: number[]; sentence: Utterance }
  /** `text`가 그 소스의 직전 중간 글을 대신한다. 빈 글이면 지운다. */
  | { type: "interimUpdated"; origin: AudioOrigin; text: string }
  /** `text`는 그 발화의 번역 중 지금까지 나온 전체다. */
  | { type: "translationUpdated"; utteranceId: number; text: string }
  /** 받아쓰기가 뒤처지기 시작했거나(`true`) 다시 따라잡았다(`false`). */
  | { type: "paceChanged"; isBehind: boolean }
  | { type: "failed"; about: Problem["about"]; message: string };

export const initialOverlayState: OverlayState = {
  status: { kind: "off" },
  captions: [],
  interim: {},
  problem: null,
  isFallingBehind: false,
};

export function overlayReducer(
  state: OverlayState,
  event: OverlayEvent,
): OverlayState {
  switch (event.type) {
    case "statusChanged": {
      const isStartingFresh =
        state.status.kind === "off" && event.status.kind !== "off";
      const isListening = event.status.kind === "on";
      return {
        status: event.status,
        // 새로 켜면 지난 회의의 자막과 문제를 지운다.
        captions: isStartingFresh ? [] : state.captions,
        problem: isStartingFresh ? null : state.problem,
        // 듣고 있지 않으면 바뀔 글도 없고, 뒤처질 받아쓰기도 없다.
        interim: isListening ? state.interim : {},
        isFallingBehind: isListening ? state.isFallingBehind : false,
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
        problem: without(state.problem, "listening"),
      };
    }
    case "utterancesMerged":
      return {
        ...state,
        captions: mergeCaptions(
          state.captions,
          event.replacedIds,
          event.sentence,
        ),
      };
    case "interimUpdated": {
      const interim = { ...state.interim };
      if (event.text === "") delete interim[event.origin];
      else interim[event.origin] = event.text;
      return { ...state, interim };
    }
    case "translationUpdated":
      return {
        ...state,
        // 이미 화면에서 밀려난 발화의 번역이면 자막은 바뀌지 않는다.
        captions: state.captions.map((caption) =>
          caption.id === event.utteranceId
            ? { ...caption, translation: event.text }
            : caption,
        ),
        problem: without(state.problem, "translation"),
      };
    case "paceChanged":
      return { ...state, isFallingBehind: event.isBehind };
    case "failed":
      return {
        ...state,
        problem: { about: event.about, message: event.message },
      };
  }
}

/**
 * 절 단위로 나뉘어 있던 자막들을 한 문장의 자막으로 바꾼다.
 *
 * 문장 전체의 번역은 조금 뒤에 온다. 그때까지 번역 줄이 비지 않도록, 절마다 해 둔 번역을
 * 이어 붙여 둔다. 대체할 자막이 이미 화면에서 밀려났으면 아무것도 하지 않는다.
 */
function mergeCaptions(
  captions: Caption[],
  replacedIds: number[],
  sentence: Utterance,
): Caption[] {
  const replaced = captions.filter((caption) =>
    replacedIds.includes(caption.id),
  );
  if (replaced.length === 0) return captions;

  const translationsSoFar = replaced
    .map((caption) => caption.translation)
    .filter((translation) => translation !== null);
  const merged: Caption = {
    id: sentence.id,
    origin: sentence.origin,
    original: sentence.text,
    translation:
      translationsSoFar.length > 0 ? translationsSoFar.join(" ") : null,
  };

  const position = captions.indexOf(replaced[0]);
  const others = captions.filter((caption) => !replaced.includes(caption));
  return [...others.slice(0, position), merged, ...others.slice(position)];
}

/**
 * 같은 종류의 일이 다시 잘되기 시작했으면 그 문제를 치운다.
 *
 * 종류를 가리는 이유: 번역이 계속 실패하는 동안에도 받아쓰기는 잘되는데, 그때마다
 * 번역 문제를 지우면 사용자는 왜 번역이 안 나오는지 알 길이 없다.
 */
function without(
  problem: Problem | null,
  resolved: Problem["about"],
): Problem | null {
  return problem?.about === resolved ? null : problem;
}
