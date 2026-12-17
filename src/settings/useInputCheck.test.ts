import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as ipc from "../lib/ipc";
import { useInputCheck } from "./useInputCheck";

// Rust 쪽 통신을 가짜로 바꾼다. 이벤트는 테스트가 직접 일으킨다.
vi.mock("../lib/ipc");

/** Rust가 보낸 것처럼 이벤트를 일으키는 함수들. */
let emit: {
  audioLevel: (level: ipc.AudioLevel) => void;
  inputCheckStopped: () => void;
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(ipc.startInputCheck).mockResolvedValue();
  vi.mocked(ipc.stopInputCheck).mockResolvedValue();
  vi.mocked(ipc.onAudioLevel).mockImplementation(async (handler) => {
    emit = { ...emit, audioLevel: handler };
    return () => {};
  });
  vi.mocked(ipc.onInputCheckStopped).mockImplementation(async (handler) => {
    emit = { ...emit, inputCheckStopped: handler };
    return () => {};
  });
});

describe("useInputCheck", () => {
  it("처음에는 꺼져 있다", () => {
    const { result } = renderHook(() => useInputCheck());

    expect(result.current).toMatchObject({
      isRunning: false,
      levels: {},
      error: null,
    });
  });

  it("시작하면 들어오는 소리 크기를 소스별로 기억한다", async () => {
    const { result } = renderHook(() => useInputCheck());

    await act(() => result.current.start());
    act(() => emit.audioLevel({ origin: "systemAudio", level: 0.3 }));
    act(() => emit.audioLevel({ origin: "microphone", level: 0.7 }));
    act(() => emit.audioLevel({ origin: "systemAudio", level: 0.5 }));

    expect(result.current.isRunning).toBe(true);
    expect(result.current.levels).toEqual({
      systemAudio: 0.5,
      microphone: 0.7,
    });
  });

  it("시작하지 못하면 꺼진 채로 이유를 알려준다", async () => {
    vi.mocked(ipc.startInputCheck).mockRejectedValue(
      "마이크 장치를 찾을 수 없습니다.",
    );
    const { result } = renderHook(() => useInputCheck());

    await act(() => result.current.start());

    expect(result.current.isRunning).toBe(false);
    expect(result.current.error).toBe("마이크 장치를 찾을 수 없습니다.");
  });

  it("중지하면 캡처를 멈추고 값을 비운다", async () => {
    const { result } = renderHook(() => useInputCheck());
    await act(() => result.current.start());
    act(() => emit.audioLevel({ origin: "microphone", level: 0.7 }));

    await act(() => result.current.stop());
    // 중지 직후에 늦게 도착한 값.
    act(() => emit.audioLevel({ origin: "microphone", level: 0.9 }));

    expect(ipc.stopInputCheck).toHaveBeenCalled();
    expect(result.current).toMatchObject({ isRunning: false, levels: {} });
  });

  it("설정 창이 닫혀 저절로 끝나면 꺼진 상태로 돌아간다", async () => {
    const { result } = renderHook(() => useInputCheck());
    await act(() => result.current.start());

    act(() => emit.inputCheckStopped());

    expect(result.current).toMatchObject({ isRunning: false, levels: {} });
  });

  it("화면이 사라지면 캡처를 멈춘다", async () => {
    const { result, unmount } = renderHook(() => useInputCheck());
    await act(() => result.current.start());
    vi.mocked(ipc.stopInputCheck).mockClear();

    unmount();

    expect(ipc.stopInputCheck).toHaveBeenCalledOnce();
  });
});
