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

    // 목록 끝에는 언제나 "직접 입력"이 있다.
    expect(optionNames(modelSelect).slice(0, -1)).toEqual(MODELS.claude);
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

  describe("모델 이름 직접 입력", () => {
    /** 목록을 불러온 뒤 "직접 입력"을 고르고, 이름을 적는 입력을 돌려준다. */
    async function startTyping(): Promise<HTMLElement> {
      await screen.findByRole("option", { name: "claude-haiku-5-5" });
      await userEvent.selectOptions(
        screen.getByLabelText("번역 모델"),
        "직접 입력…",
      );
      return screen.getByLabelText("번역 모델 이름");
    }

    it("목록에서 고르는 동안에는 이름 입력을 보여주지 않는다", async () => {
      renderField({});
      await screen.findByRole("option", { name: "claude-haiku-5-5" });

      expect(screen.queryByLabelText("번역 모델 이름")).not.toBeInTheDocument();
    });

    it("직접 입력을 고르면 지금 모델 이름에서 고쳐 쓰기 시작한다", async () => {
      const { chosen } = renderField({});

      const nameInput = await startTyping();

      expect(nameInput).toHaveValue("claude-opus-5-5");
      expect(chosen().model).toBe("claude-opus-5-5");
    });

    it("목록에 없는 이름을 적으면 그 이름을 알린다", async () => {
      const { chosen } = renderField({});
      const nameInput = await startTyping();

      await userEvent.clear(nameInput);
      await userEvent.type(nameInput, "team-a/claude-sonnet");

      expect(chosen()).toEqual({
        provider: "claude",
        model: "team-a/claude-sonnet",
      });
    });

    it("이름을 지우는 동안 목록의 첫 모델로 되돌리지 않는다", async () => {
      const { chosen } = renderField({});
      const nameInput = await startTyping();

      await userEvent.clear(nameInput);

      expect(chosen().model).toBe("");
      expect(nameInput).toHaveValue("");
    });

    it("붙여 넣을 때 딸려 온 빈칸은 없앤다", async () => {
      const { chosen } = renderField({});
      const nameInput = await startTyping();

      await userEvent.clear(nameInput);
      await userEvent.click(nameInput);
      await userEvent.paste("  claude-sonnet-5-5\n");

      expect(chosen().model).toBe("claude-sonnet-5-5");
    });

    it("목록에서 다시 고르면 이름 입력을 닫는다", async () => {
      const { chosen } = renderField({});
      await startTyping();

      await userEvent.selectOptions(
        screen.getByLabelText("번역 모델"),
        "claude-haiku-5-5",
      );

      expect(screen.queryByLabelText("번역 모델 이름")).not.toBeInTheDocument();
      expect(chosen().model).toBe("claude-haiku-5-5");
    });

    it("저장해 둔 이름이 목록에 없어도 목록에서 그 이름을 고른 것으로 보여준다", async () => {
      renderField({
        initial: { provider: "claude", model: "team-a/claude-sonnet" },
      });
      await screen.findByRole("option", { name: "claude-haiku-5-5" });

      expect(screen.getByLabelText("번역 모델")).toHaveValue(
        "team-a/claude-sonnet",
      );
    });

    it("서비스를 바꾸면 이름 입력을 닫고 그 서비스의 첫 모델을 고른다", async () => {
      const { chosen } = renderField({});
      await startTyping();

      await userEvent.selectOptions(
        screen.getByLabelText("번역 서비스"),
        "ollama",
      );
      await screen.findByRole("option", { name: "gemma3:12b" });

      expect(screen.queryByLabelText("번역 모델 이름")).not.toBeInTheDocument();
      expect(chosen()).toEqual({ provider: "ollama", model: "qwen3:8b" });
    });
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
