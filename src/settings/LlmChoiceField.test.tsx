import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import type { LlmChoice, LlmProvider } from "../lib/settings";
import { LlmChoiceField } from "./LlmChoiceField";

const MODELS: Record<LlmProvider, string[]> = {
  claude: ["claude-opus-5-5", "claude-haiku-5-5"],
  ollama: ["qwen3:8b", "gemma3:12b"],
};

/**
 * 실제 설정 화면처럼, 고른 값을 들고 있다가 다시 내려주는 부모와 함께 그린다.
 * 마지막으로 고른 값은 `chosen()`으로 본다.
 */
function renderField(options: {
  initial?: LlmChoice;
  loadModels?: (provider: LlmProvider) => Promise<string[]>;
}) {
  const loadModels = vi.fn(
    options.loadModels ??
      ((provider: LlmProvider) => Promise.resolve(MODELS[provider])),
  );
  let latest = options.initial ?? {
    provider: "claude" as const,
    model: "claude-opus-5-5",
  };

  function Parent() {
    const [choice, setChoice] = useState(latest);
    latest = choice;
    return (
      <LlmChoiceField
        purpose="번역"
        hint="자막에 바로 쓰입니다."
        choice={choice}
        ollamaUrl="http://localhost:11434"
        loadModels={loadModels}
        onChange={setChoice}
      />
    );
  }
  render(<Parent />);
  return { loadModels, chosen: () => latest };
}

function optionNames(select: HTMLElement): string[] {
  return Array.from(select.querySelectorAll("option")).map(
    (option) => option.value,
  );
}

describe("LlmChoiceField", () => {
  it("고른 서비스의 모델 목록을 불러와 보여준다", async () => {
    renderField({});

    const modelSelect = await screen.findByLabelText("번역 모델");
    await screen.findByRole("option", { name: "claude-haiku-5-5" });

    expect(optionNames(modelSelect)).toEqual(MODELS.claude);
    expect(modelSelect).toHaveValue("claude-opus-5-5");
  });

  it("모델을 고르면 그 값을 알린다", async () => {
    const { chosen } = renderField({});
    await screen.findByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 모델"),
      "claude-haiku-5-5",
    );

    expect(chosen()).toEqual({ provider: "claude", model: "claude-haiku-5-5" });
  });

  it("서비스를 바꾸면 그 서비스의 목록을 불러와 첫 모델을 고른다", async () => {
    const { chosen, loadModels } = renderField({});
    await screen.findByRole("option", { name: "claude-haiku-5-5" });

    await userEvent.selectOptions(
      screen.getByLabelText("번역 서비스"),
      "ollama",
    );
    await screen.findByRole("option", { name: "gemma3:12b" });

    expect(loadModels).toHaveBeenLastCalledWith(
      "ollama",
      "http://localhost:11434",
    );
    expect(chosen()).toEqual({ provider: "ollama", model: "qwen3:8b" });
  });

  it("목록을 불러오지 못하면 이유를 보여주고, 저장해 둔 모델은 유지한다", async () => {
    const { chosen } = renderField({
      initial: { provider: "ollama", model: "qwen3:8b" },
      loadModels: () =>
        Promise.reject(
          "Ollama에 연결할 수 없습니다. 실행 중인지 확인해 주세요.",
        ),
    });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Ollama에 연결할 수 없습니다.",
    );
    expect(screen.getByLabelText("번역 모델")).toHaveValue("qwen3:8b");
    expect(chosen().model).toBe("qwen3:8b");
  });

  it("새로고침을 누르면 목록을 다시 불러온다", async () => {
    let installed = ["qwen3:8b"];
    renderField({
      initial: { provider: "ollama", model: "qwen3:8b" },
      loadModels: () => Promise.resolve(installed),
    });
    await screen.findByRole("option", { name: "qwen3:8b" });

    installed = ["qwen3:8b", "gemma3:12b"];
    await userEvent.click(
      screen.getByRole("button", { name: "목록 새로고침" }),
    );

    expect(
      await screen.findByRole("option", { name: "gemma3:12b" }),
    ).toBeInTheDocument();
  });
});
