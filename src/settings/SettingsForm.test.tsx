import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Settings } from "../lib/settings";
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

function renderForm(handlers: {
  onSave?: (settings: Settings) => Promise<void>;
  onPickFolder?: () => Promise<string | null>;
}) {
  const onSave = handlers.onSave ?? vi.fn().mockResolvedValue(undefined);
  const onPickFolder = handlers.onPickFolder ?? vi.fn().mockResolvedValue(null);
  render(
    <SettingsForm
      initialSettings={savedSettings}
      onSave={onSave}
      onPickFolder={onPickFolder}
      loadModels={loadModels}
    />,
  );
  return { onSave, onPickFolder };
}

/** 서비스마다 모델이 두 개씩 있는 가짜 목록. */
const loadModels = (provider: string) =>
  Promise.resolve(
    provider === "claude"
      ? ["claude-opus-5-5", "claude-haiku-5-5"]
      : ["qwen3:8b", "gemma3:12b"],
  );

describe("SettingsForm", () => {
  it("번역과 요약에 서로 다른 모델을 골라 저장할 수 있다", async () => {
    const { onSave } = renderForm({});
    await screen.findAllByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 모델"),
      "claude-haiku-5-5",
    );
    await userEvent.selectOptions(
      screen.getByLabelText("요약 서비스"),
      "ollama",
    );
    await screen.findByRole("option", { name: "gemma3:12b" });
    await userEvent.click(screen.getByRole("button", { name: "저장" }));

    expect(onSave).toHaveBeenCalledWith({
      ...savedSettings,
      translation: { provider: "claude", model: "claude-haiku-5-5" },
      summary: { provider: "ollama", model: "qwen3:8b" },
    });
  });

  it("고친 값을 저장 버튼을 누를 때 넘긴다", async () => {
    const { onSave } = renderForm({});

    await userEvent.click(screen.getByLabelText(/내 목소리/));
    await userEvent.selectOptions(
      screen.getByLabelText("음성 인식 모델"),
      "base",
    );
    expect(onSave).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "저장" }));

    expect(onSave).toHaveBeenCalledWith({
      ...savedSettings,
      audio: {
        captureSystemAudio: true,
        captureMicrophone: false,
        skipMicrophoneEcho: true,
      },
      whisperModel: "base",
    });
    expect(screen.getByRole("status")).toHaveTextContent("저장했습니다.");
  });

  it("저장에 실패하면 이유를 보여준다", async () => {
    renderForm({
      onSave: vi.fn().mockRejectedValue("오디오 입력을 하나 이상 켜야 합니다."),
    });

    await userEvent.click(screen.getByRole("button", { name: "저장" }));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "오디오 입력을 하나 이상 켜야 합니다.",
    );
  });

  it("저장 후 값을 다시 고치면 '저장했습니다' 표시를 지운다", async () => {
    renderForm({});
    await userEvent.click(screen.getByRole("button", { name: "저장" }));

    await userEvent.click(screen.getByLabelText(/내 목소리/));

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("저장 폴더를 정하지 않았으면 기본 위치를 알려준다", () => {
    renderForm({});

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "문서/desktrans (기본값)",
    );
  });

  it("고른 폴더를 보여주고 저장할 때 넘긴다", async () => {
    const { onSave } = renderForm({
      onPickFolder: vi.fn().mockResolvedValue("/Users/me/meetings"),
    });

    await userEvent.click(screen.getByRole("button", { name: "폴더 선택" }));
    await userEvent.click(screen.getByRole("button", { name: "저장" }));

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "/Users/me/meetings",
    );
    expect(onSave).toHaveBeenCalledWith({
      ...savedSettings,
      outputDir: "/Users/me/meetings",
    });
  });

  it("폴더 선택을 취소하면 기존 값을 유지한다", async () => {
    renderForm({ onPickFolder: vi.fn().mockResolvedValue(null) });

    await userEvent.click(screen.getByRole("button", { name: "폴더 선택" }));

    expect(screen.getByLabelText("회의록 저장 폴더")).toHaveValue(
      "문서/desktrans (기본값)",
    );
  });
});
