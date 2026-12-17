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

describe("overlayReducer", () => {
  it("처음에는 꺼져 있고 자막이 없다", () => {
    expect(initialOverlayState).toEqual({
      status: { kind: "off" },
      captions: [],
      error: null,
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

  it("받아쓴 발화를 자막으로 쌓는다", () => {
    const state = after(
      turnedOn,
      { type: "utteranceHeard", utterance: utterance(1, "Hello.") },
      { type: "utteranceHeard", utterance: utterance(2, "Welcome.") },
    );

    expect(state.captions).toEqual([
      { id: 1, origin: "systemAudio", original: "Hello.", translation: null },
      { id: 2, origin: "systemAudio", original: "Welcome.", translation: null },
    ]);
  });

  it("자막이 넘치면 오래된 것부터 버린다", () => {
    const heard = Array.from({ length: MAX_CAPTIONS + 2 }, (_, index) => ({
      type: "utteranceHeard" as const,
      utterance: utterance(index + 1, `Sentence ${index + 1}.`),
    }));

    const state = after(turnedOn, ...heard);

    expect(state.captions.map((caption) => caption.id)).toEqual([3, 4, 5]);
  });

  it("꺼도 마지막 자막은 남겨 둔다", () => {
    const state = after(
      turnedOn,
      { type: "utteranceHeard", utterance: utterance(1, "Goodbye.") },
      turnedOff,
    );

    expect(state.captions).toHaveLength(1);
  });

  it("다시 켜면 지난 자막과 오류를 지운다", () => {
    const state = after(
      turnedOn,
      { type: "utteranceHeard", utterance: utterance(1, "Old meeting.") },
      { type: "failed", message: "모델 오류" },
      turnedOff,
      { type: "statusChanged", status: { kind: "loadingModel" } },
    );

    expect(state.captions).toEqual([]);
    expect(state.error).toBeNull();
  });

  it("켜는 도중의 상태 변화로는 자막을 지우지 않는다", () => {
    const state = after(
      { type: "statusChanged", status: { kind: "loadingModel" } },
      turnedOn,
      { type: "utteranceHeard", utterance: utterance(1, "Hello.") },
      turnedOn,
    );

    expect(state.captions).toHaveLength(1);
  });

  it("번역이 도착하면 해당 발화의 자막에 붙인다", () => {
    const state = after(
      turnedOn,
      { type: "utteranceHeard", utterance: utterance(1, "Hello.") },
      { type: "utteranceHeard", utterance: utterance(2, "Welcome.") },
      { type: "translationUpdated", utteranceId: 1, text: "안녕" },
      { type: "translationUpdated", utteranceId: 1, text: "안녕하세요." },
    );

    expect(state.captions.map((caption) => caption.translation)).toEqual([
      "안녕하세요.",
      null,
    ]);
  });

  it("화면에서 밀려난 발화의 번역은 무시한다", () => {
    const heard = Array.from({ length: MAX_CAPTIONS + 1 }, (_, index) => ({
      type: "utteranceHeard" as const,
      utterance: utterance(index + 1, `Sentence ${index + 1}.`),
    }));

    const state = after(turnedOn, ...heard, {
      type: "translationUpdated",
      utteranceId: 1,
      text: "첫 문장.",
    });

    expect(
      state.captions.every((caption) => caption.translation === null),
    ).toBe(true);
  });

  it("문제가 생기면 기억했다가, 다음 발화가 들리면 치운다", () => {
    const failed = after(turnedOn, { type: "failed", message: "모델 오류" });
    const recovered = overlayReducer(failed, {
      type: "utteranceHeard",
      utterance: utterance(1, "Back again."),
    });

    expect(failed.error).toBe("모델 오류");
    expect(recovered.error).toBeNull();
  });
});
