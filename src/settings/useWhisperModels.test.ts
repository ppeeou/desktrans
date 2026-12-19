import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as ipc from "../lib/ipc";
import type { WhisperModel } from "../lib/settings";
import { useWhisperModels } from "./useWhisperModels";

// Rust 쪽 통신을 가짜로 바꾼다. 이벤트는 테스트가 직접 일으킨다.
vi.mock("../lib/ipc");

/** 받아 둔 모델(`installed`)과 내려받는 중인 모델만 정해서 만든 상태. */
function library(
  installed: WhisperModel[],
  downloading: WhisperModel | null = null,
): ipc.WhisperModelLibrary {
  const models: WhisperModel[] = ["base", "small", "large-v3-turbo"];
  return {
    models: models.map((model) => ({
      model,
      downloadBytes: 100,
      installedBytes: installed.includes(model) ? 100 : null,
    })),
    inUse: null,
    downloading,
  };
}

/** Rust가 보낸 것처럼 이벤트를 일으키는 함수들. */
let emit: {
  modelsChanged: () => void;
  download: (download: ipc.WhisperModelDownload) => void;
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(ipc.listWhisperModels).mockResolvedValue(library([]));
  vi.mocked(ipc.downloadWhisperModel).mockResolvedValue();
  vi.mocked(ipc.deleteWhisperModel).mockResolvedValue();
  vi.mocked(ipc.importWhisperModel).mockResolvedValue();
  vi.mocked(ipc.openWhisperModelFolder).mockResolvedValue();
  vi.mocked(ipc.onWhisperModelsChanged).mockImplementation(async (handler) => {
    emit = { ...emit, modelsChanged: handler };
    return () => {};
  });
  vi.mocked(ipc.onWhisperModelDownload).mockImplementation(async (handler) => {
    emit = { ...emit, download: handler };
    return () => {};
  });
});

/** 처음 상태를 다 불러온 훅. */
async function loadedHook() {
  const hook = renderHook(() => useWhisperModels());
  await waitFor(() => expect(hook.result.current.library).not.toBeNull());
  return hook;
}

describe("useWhisperModels", () => {
  it("열리면 모델들의 상태를 불러온다", async () => {
    vi.mocked(ipc.listWhisperModels).mockResolvedValue(library(["small"]));

    const { result } = await loadedHook();

    expect(result.current.library).toEqual(library(["small"]));
    expect(result.current.downloads).toEqual({});
  });

  it("내려받기를 시키면 첫 진행 상황이 오기 전에도 받는 중으로 보인다", async () => {
    // 끝나지 않는 내려받기.
    vi.mocked(ipc.downloadWhisperModel).mockReturnValue(new Promise(() => {}));
    const { result } = await loadedHook();

    act(() => result.current.download("base"));

    expect(ipc.downloadWhisperModel).toHaveBeenCalledWith("base");
    expect(result.current.downloads).toEqual({
      base: { downloadedBytes: 0, totalBytes: null },
    });
  });

  it("진행 상황이 오면 그 모델의 것으로 기억한다", async () => {
    const { result } = await loadedHook();

    act(() =>
      emit.download({ model: "base", downloadedBytes: 40, totalBytes: 100 }),
    );

    expect(result.current.downloads).toEqual({
      base: { downloadedBytes: 40, totalBytes: 100 },
    });
  });

  it("다 받았다는 알림이 오면 상태를 다시 불러오고 진행 표시를 거둔다", async () => {
    const { result } = await loadedHook();
    act(() =>
      emit.download({ model: "base", downloadedBytes: 40, totalBytes: 100 }),
    );

    vi.mocked(ipc.listWhisperModels).mockResolvedValue(library(["base"]));
    act(() => emit.modelsChanged());

    await waitFor(() =>
      expect(result.current.library).toEqual(library(["base"])),
    );
    expect(result.current.downloads).toEqual({});
  });

  it("다른 일로 알림이 와도 아직 받고 있는 모델의 진행 표시는 남긴다", async () => {
    const { result } = await loadedHook();
    act(() =>
      emit.download({ model: "base", downloadedBytes: 40, totalBytes: 100 }),
    );

    vi.mocked(ipc.listWhisperModels).mockResolvedValue(library([], "base"));
    act(() => emit.modelsChanged());

    await waitFor(() =>
      expect(result.current.library?.downloading).toBe("base"),
    );
    expect(result.current.downloads).toEqual({
      base: { downloadedBytes: 40, totalBytes: 100 },
    });
  });

  it("내려받는 도중에 창을 열어도 받는 중으로 보인다", async () => {
    vi.mocked(ipc.listWhisperModels).mockResolvedValue(library([], "small"));

    const { result } = await loadedHook();

    await waitFor(() =>
      expect(result.current.downloads).toEqual({
        small: { downloadedBytes: 0, totalBytes: null },
      }),
    );
  });

  it("내려받지 못하면 이유를 알려준다", async () => {
    vi.mocked(ipc.downloadWhisperModel).mockRejectedValue(
      "모델을 내려받을 수 없습니다.",
    );
    const { result } = await loadedHook();

    act(() => result.current.download("base"));

    await waitFor(() =>
      expect(result.current.error).toBe("모델을 내려받을 수 없습니다."),
    );
  });

  it("다음 동작을 시작하면 지난 실패의 이유를 지운다", async () => {
    vi.mocked(ipc.deleteWhisperModel).mockRejectedValueOnce(
      "지금 번역에 쓰고 있는 모델은 지울 수 없습니다.",
    );
    const { result } = await loadedHook();
    act(() => result.current.remove("small"));
    await waitFor(() => expect(result.current.error).not.toBeNull());

    act(() => result.current.remove("small"));

    expect(result.current.error).toBeNull();
  });

  it("고른 파일을 그 모델로 가져온다", async () => {
    vi.mocked(ipc.pickWhisperModelFile).mockResolvedValue("/downloads/m.bin");
    const { result } = await loadedHook();

    act(() => result.current.importFile("small"));

    await waitFor(() =>
      expect(ipc.importWhisperModel).toHaveBeenCalledWith(
        "small",
        "/downloads/m.bin",
      ),
    );
    await waitFor(() => expect(result.current.importing).toBeNull());
  });

  it("파일 고르기를 취소하면 아무것도 가져오지 않는다", async () => {
    vi.mocked(ipc.pickWhisperModelFile).mockResolvedValue(null);
    const { result } = await loadedHook();

    act(() => result.current.importFile("small"));

    await waitFor(() => expect(ipc.pickWhisperModelFile).toHaveBeenCalled());
    expect(ipc.importWhisperModel).not.toHaveBeenCalled();
    expect(result.current.importing).toBeNull();
  });
});
