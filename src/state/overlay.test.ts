import { describe, expect, it } from "vitest";
import type { Utterance } from "../lib/ipc";
import {
  MAX_CAPTIONS,
  initialOverlayState,
  overlayReducer,
  type OverlayEvent,
  type OverlayState,
} from "./overlay";

function utterance(id: number, text: string): Utterance {
  return {
    id,
    origin: "systemAudio",
    text,
    language: "en",
    startedAfterMs: id * 1000,
  };
}

function heard(id: number, text: string): OverlayEvent {
  return { type: "utteranceHeard", utterance: utterance(id, text) };
}

/** 처음 상태에서 이벤트들을 차례로 적용한 결과. */
function after(...events: OverlayEvent[]): OverlayState {
  return events.reduce(overlayReducer, initialOverlayState);
}

const turnedOn: OverlayEvent = {
  type: "statusChanged",
  status: { kind: "on" },
};
const turnedOff: OverlayEvent = {
  type: "statusChanged",
  status: { kind: "off" },
};
const translationFailed: OverlayEvent = {
  type: "failed",
  about: "translation",
  message: "Claude API 키가 없습니다.",
};
const transcriptionFailed: OverlayEvent = {
  type: "failed",
  about: "listening",
  message: "모델 오류",
};

describe("overlayReducer", () => {
  it("처음에는 꺼져 있고 보여줄 것이 없다", () => {
    expect(initialOverlayState).toEqual({
      status: { kind: "off" },
      captions: [],
      interim: {},
      problem: null,
      isFallingBehind: false,
    });
  });

  it("상태가 바뀌면 그대로 반영한다", () => {
    const state = after({
      type: "statusChanged",
      status: { kind: "downloadingModel", downloadedBytes: 5, totalBytes: 10 },
    });

    expect(state.status).toEqual({
      kind: "downloadingModel",
      downloadedBytes: 5,
      totalBytes: 10,
    });
  });

  it("확정된 발화를 자막으로 쌓는다", () => {
    const state = after(turnedOn, heard(1, "Hello."), heard(2, "Welcome."));

    expect(state.captions).toEqual([
      { id: 1, origin: "systemAudio", original: "Hello.", translation: null },
      { id: 2, origin: "systemAudio", original: "Welcome.", translation: null },
    ]);
  });

  it("자막이 넘치면 오래된 것부터 버린다", () => {
    const manyUtterances = Array.from(
      { length: MAX_CAPTIONS + 2 },
      (_, index) => heard(index + 1, `Sentence ${index + 1}.`),
    );

    const state = after(turnedOn, ...manyUtterances);

    expect(state.captions.map((caption) => caption.id)).toEqual([3, 4, 5]);
  });

  describe("말하는 중이라 아직 바뀔 수 있는 글", () => {
    it("소스마다 가장 최근 글 하나만 기억한다", () => {
      const state = after(
        turnedOn,
        { type: "interimUpdated", origin: "systemAudio", text: "Good" },
        { type: "interimUpdated", origin: "microphone", text: "네" },
        { type: "interimUpdated", origin: "systemAudio", text: "Good morning" },
      );

      expect(state.interim).toEqual({
        systemAudio: "Good morning",
        microphone: "네",
      });
    });

    it("빈 글이 오면 그 소스의 글을 지운다", () => {
      const state = after(
        turnedOn,
        { type: "interimUpdated", origin: "systemAudio", text: "Good morning" },
        { type: "interimUpdated", origin: "systemAudio", text: "" },
      );

      expect(state.interim).toEqual({});
    });

    it("확정된 자막과는 따로 논다", () => {
      const state = after(
        turnedOn,
        {
          type: "interimUpdated",
          origin: "systemAudio",
          text: "Good morning everyone. Let's",
        },
        heard(1, "Good morning everyone."),
        { type: "interimUpdated", origin: "systemAudio", text: "Let's get" },
      );

      expect(state.captions.map((caption) => caption.original)).toEqual([
        "Good morning everyone.",
      ]);
      expect(state.interim).toEqual({ systemAudio: "Let's get" });
    });

    it("끄면 지운다", () => {
      const state = after(
        turnedOn,
        { type: "interimUpdated", origin: "systemAudio", text: "Good morning" },
        { type: "statusChanged", status: { kind: "finishing" } },
      );

      expect(state.interim).toEqual({});
    });
  });

  describe("문장이 끝나 절들을 한 문장으로 합칠 때", () => {
    const pieces: OverlayEvent[] = [
      heard(1, "Hello."),
      heard(2, "We ship on Friday"),
      {
        type: "translationUpdated",
        utteranceId: 2,
        text: "금요일에 출시합니다",
      },
      heard(3, "because the tests passed."),
      {
        type: "translationUpdated",
        utteranceId: 3,
        text: "테스트가 통과했기 때문에.",
      },
    ];
    const merged: OverlayEvent = {
      type: "utterancesMerged",
      replacedIds: [2, 3],
      sentence: utterance(4, "We ship on Friday because the tests passed."),
    };

    it("절 자막들을 문장 자막 하나로 바꾸고, 다른 자막의 자리는 그대로 둔다", () => {
      const state = after(turnedOn, ...pieces, merged, heard(5, "Next."));

      expect(state.captions.map((caption) => caption.original)).toEqual([
        "Hello.",
        "We ship on Friday because the tests passed.",
        "Next.",
      ]);
    });

    it("문장 전체의 번역이 오기 전에는 절마다 해 둔 번역을 이어 보여준다", () => {
      const state = after(turnedOn, ...pieces, merged);

      expect(state.captions[1]).toEqual({
        id: 4,
        origin: "systemAudio",
        original: "We ship on Friday because the tests passed.",
        translation: "금요일에 출시합니다 테스트가 통과했기 때문에.",
      });
    });

    it("문장 전체의 번역이 오면 그것으로 바꾼다", () => {
      const state = after(turnedOn, ...pieces, merged, {
        type: "translationUpdated",
        utteranceId: 4,
        text: "테스트가 통과해서 금요일에 출시합니다.",
      });

      expect(state.captions[1].translation).toBe(
        "테스트가 통과해서 금요일에 출시합니다.",
      );
    });

    it("번역된 절이 하나도 없었으면 번역 줄은 비워 둔다", () => {
      const state = after(
        turnedOn,
        heard(1, "We ship on Friday"),
        heard(2, "because the tests passed."),
        {
          type: "utterancesMerged",
          replacedIds: [1, 2],
          sentence: utterance(3, "We ship on Friday because the tests passed."),
        },
      );

      expect(state.captions).toEqual([
        {
          id: 3,
          origin: "systemAudio",
          original: "We ship on Friday because the tests passed.",
          translation: null,
        },
      ]);
    });

    it("합쳐진 뒤 늦게 도착한 절의 번역은 무시한다", () => {
      const state = after(turnedOn, ...pieces, merged, {
        type: "translationUpdated",
        utteranceId: 3,
        text: "늦게 온 조각 번역",
      });

      expect(state.captions.map((caption) => caption.translation)).toEqual([
        null,
        "금요일에 출시합니다 테스트가 통과했기 때문에.",
      ]);
    });

    it("대체할 자막이 이미 화면에서 밀려났으면 되살리지 않는다", () => {
      const manyUtterances = Array.from({ length: MAX_CAPTIONS }, (_, index) =>
        heard(index + 10, `Later sentence ${index}.`),
      );

      const state = after(turnedOn, ...pieces, ...manyUtterances, merged);

      expect(state.captions.map((caption) => caption.id)).toEqual([10, 11, 12]);
    });
  });

  it("꺼도 마지막 자막은 남겨 둔다", () => {
    const state = after(turnedOn, heard(1, "Goodbye."), turnedOff);

    expect(state.captions).toHaveLength(1);
  });

  it("다시 켜면 지난 자막과 문제를 지운다", () => {
    const state = after(
      turnedOn,
      heard(1, "Old meeting."),
      translationFailed,
      turnedOff,
      { type: "statusChanged", status: { kind: "loadingModel" } },
    );

    expect(state.captions).toEqual([]);
    expect(state.problem).toBeNull();
  });

  it("켜는 도중의 상태 변화로는 자막을 지우지 않는다", () => {
    const state = after(
      { type: "statusChanged", status: { kind: "loadingModel" } },
      turnedOn,
      heard(1, "Hello."),
      turnedOn,
    );

    expect(state.captions).toHaveLength(1);
  });

  it("번역이 도착하면 해당 발화의 자막에 붙인다", () => {
    const state = after(
      turnedOn,
      heard(1, "Hello."),
      heard(2, "Welcome."),
      { type: "translationUpdated", utteranceId: 1, text: "안녕" },
      { type: "translationUpdated", utteranceId: 1, text: "안녕하세요." },
    );

    expect(state.captions.map((caption) => caption.translation)).toEqual([
      "안녕하세요.",
      null,
    ]);
  });

  it("화면에서 밀려난 발화의 번역은 자막을 바꾸지 않는다", () => {
    const manyUtterances = Array.from(
      { length: MAX_CAPTIONS + 1 },
      (_, index) => heard(index + 1, `Sentence ${index + 1}.`),
    );

    const state = after(turnedOn, ...manyUtterances, {
      type: "translationUpdated",
      utteranceId: 1,
      text: "첫 문장.",
    });

    expect(
      state.captions.every((caption) => caption.translation === null),
    ).toBe(true);
  });

  describe("문제 알림", () => {
    it("번역 문제는 다음 발화가 들려도 남아 있다", () => {
      // 번역이 계속 실패하는 동안에도 받아쓰기는 잘된다. 여기서 지우면 사용자는
      // 왜 번역이 안 나오는지 알 길이 없다.
      const state = after(
        turnedOn,
        heard(1, "Hello."),
        translationFailed,
        heard(2, "Welcome."),
      );

      expect(state.problem).toEqual({
        about: "translation",
        message: "Claude API 키가 없습니다.",
      });
    });

    it("번역 문제는 번역이 다시 나오면 치운다", () => {
      const state = after(turnedOn, heard(1, "Hello."), translationFailed, {
        type: "translationUpdated",
        utteranceId: 1,
        text: "안녕하세요.",
      });

      expect(state.problem).toBeNull();
    });

    it("받아쓰기 문제는 다음 발화가 들리면 치운다", () => {
      const state = after(
        turnedOn,
        transcriptionFailed,
        heard(1, "Back again."),
      );

      expect(state.problem).toBeNull();
    });

    it("받아쓰기 문제는 번역이 나와도 남아 있다", () => {
      const state = after(turnedOn, heard(1, "Hello."), transcriptionFailed, {
        type: "translationUpdated",
        utteranceId: 1,
        text: "안녕하세요.",
      });

      expect(state.problem?.about).toBe("listening");
    });
  });

  describe("받아쓰기 지연 알림", () => {
    const fellBehind: OverlayEvent = { type: "paceChanged", isBehind: true };
    const caughtUp: OverlayEvent = { type: "paceChanged", isBehind: false };

    it("받아쓰기가 뒤처지면 알리고, 자막이 이어져도 알림은 남는다", () => {
      const state = after(turnedOn, fellBehind, heard(1, "Hello."));

      expect(state.isFallingBehind).toBe(true);
    });

    it("다시 따라잡으면 알림을 거둔다", () => {
      const state = after(turnedOn, fellBehind, caughtUp);

      expect(state.isFallingBehind).toBe(false);
    });

    it("번역을 끄면 알림을 거둔다", () => {
      const state = after(turnedOn, fellBehind, turnedOff);

      expect(state.isFallingBehind).toBe(false);
    });
  });
});
