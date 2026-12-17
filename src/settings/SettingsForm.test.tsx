import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { LlmProvider, Settings } from "../lib/settings";
import { SettingsForm } from "./SettingsForm";

const savedSettings: Settings = {
  audio: {
    captureSystemAudio: true,
    captureMicrophone: true,
    skipMicrophoneEcho: true,
  },
  whisperModel: "small",
  translation: { provider: "claude", model: "claude-opus-5-5" },
  summary: { provider: "claude", model: "claude-opus-5-5" },
  ollamaUrl: "http://localhost:11434",
  outputDir: null,
  overlay: { fontSizePx: 24, backgroundOpacity: 0.6 },
};

/** 서비스마다 모델이 두 개씩 있는 가짜 목록. */
const twoModelsEach = (provider: LlmProvider) =>
  Promise.resolve(
    provider === "claude"
      ? ["claude-opus-5-5", "claude-haiku-5-5"]
      : ["qwen3:8b", "gemma3:12b"],
  );

function renderForm(
  handlers: {
    onSave?: (settings: Settings) => Promise<void>;
    onPickFolder?: () => Promise<string | null>;
    loadModels?: (provider: LlmProvider) => Promise<string[]>;
  } = {},
) {
  const onSave = vi.fn(handlers.onSave ?? (() => Promise.resolve()));
  const onPickFolder = vi.fn(
    handlers.onPickFolder ?? (() => Promise.resolve(null)),
  );
  render(
    <SettingsForm
      initialSettings={savedSettings}
      onSave={onSave}
      onPickFolder={onPickFolder}
      loadModels={handlers.loadModels ?? twoModelsEach}
    />,
  );
  return { onSave, onPickFolder };
}

/** 가장 최근에 저장을 맡긴 설정. */
function lastSaved(onSave: ReturnType<typeof vi.fn>): Settings {
  return onSave.mock.calls.at(-1)?.[0] as Settings;
}

describe("SettingsForm", () => {
  it("열기만 해서는 아무것도 저장하지 않는다", async () => {
    const { onSave } = renderForm();
    await screen.findAllByRole("option", { name: "claude-haiku-5-5" });

    expect(onSave).not.toHaveBeenCalled();
  });

  it("값을 고치면 저장 버튼 없이 바로 저장한다", async () => {
    const { onSave } = renderForm();

    await userEvent.click(screen.getByLabelText(/내 목소리/));

    expect(onSave).toHaveBeenCalledOnce();
    expect(lastSaved(onSave).audio.captureMicrophone).toBe(false);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "저장했습니다.",
    );
    expect(
      screen.queryByRole("button", { name: "저장" }),
    ).not.toBeInTheDocument();
  });

  it("번역 서비스를 Ollama로 바꾸면 그 서비스의 첫 모델과 함께 저장한다", async () => {
    const { onSave } = renderForm();
    await screen.findAllByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 서비스"),
      "ollama",
    );

    await waitFor(() =>
      expect(lastSaved(onSave)?.translation).toEqual({
        provider: "ollama",
        model: "qwen3:8b",
      }),
    );
    // 요약 쪽은 건드리지 않았다.
    expect(lastSaved(onSave).summary).toEqual(savedSettings.summary);
  });

  it("모델 목록을 불러오는 동안의 '모델 없음' 상태는 저장하지 않는다", async () => {
    const { onSave } = renderForm();
    await screen.findAllByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 서비스"),
      "ollama",
    );
    await screen.findByRole("option", { name: "gemma3:12b" });

    const savedModels = onSave.mock.calls.map(
      ([settings]) => (settings as Settings).translation.model,
    );
    expect(savedModels).not.toContain("");
  });

  it("번역과 요약에 서로 다른 모델을 쓸 수 있다", async () => {
    const { onSave } = renderForm();
    await screen.findAllByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 모델"),
      "claude-haiku-5-5",
    );
    await userEvent.selectOptions(
      screen.getByLabelText("요약 서비스"),
      "ollama",
    );

    await waitFor(() =>
      expect(lastSaved(onSave)).toEqual({
        ...savedSettings,
        translation: { provider: "claude", model: "claude-haiku-5-5" },
        summary: { provider: "ollama", model: "qwen3:8b" },
      }),
    );
  });

  it("저장하지 못하면 이유를 보여준다", async () => {
    renderForm({
      onSave: () =>
        Promise.reject("시스템 오디오와 마이크 중 하나 이상은 켜야 합니다."),
    });

    await userEvent.click(screen.getByLabelText(/내 목소리/));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "저장하지 못했습니다: 시스템 오디오와 마이크 중 하나 이상은 켜야 합니다.",
    );
  });

  it("저장에 실패한 뒤 값을 다시 고쳐 저장되면 실패 표시를 지운다", async () => {
    let isFirstSave = true;
    renderForm({
      onSave: () => {
        const result = isFirstSave
          ? Promise.reject("잠시 저장할 수 없습니다.")
          : Promise.resolve();
        isFirstSave = false;
        return result;
      },
    });
    await userEvent.click(screen.getByLabelText(/내 목소리/));
    await screen.findByRole("alert");

    await userEvent.click(screen.getByLabelText(/내 목소리/));

    expect(await screen.findByRole("status")).toHaveTextContent(
      "저장했습니다.",
    );
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("저장 폴더를 정하지 않았으면 기본 위치를 알려준다", () => {
    renderForm();

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "문서/desktrans (기본값)",
    );
  });

  it("고른 폴더를 보여주고 바로 저장한다", async () => {
    const { onSave } = renderForm({
      onPickFolder: () => Promise.resolve("/Users/me/meetings"),
    });

    await userEvent.click(screen.getByRole("button", { name: "폴더 선택" }));

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "/Users/me/meetings",
    );
    await waitFor(() =>
      expect(lastSaved(onSave)?.outputDir).toBe("/Users/me/meetings"),
    );
  });

  it("폴더 선택을 취소하면 기존 값을 유지하고 저장하지 않는다", async () => {
    const { onSave } = renderForm({
      onPickFolder: () => Promise.resolve(null),
    });

    await userEvent.click(screen.getByRole("button", { name: "폴더 선택" }));

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "문서/desktrans (기본값)",
    );
    expect(onSave).not.toHaveBeenCalled();
  });
});
