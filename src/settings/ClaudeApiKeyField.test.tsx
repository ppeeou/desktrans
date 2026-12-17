import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ClaudeApiKeyField } from "./ClaudeApiKeyField";

describe("ClaudeApiKeyField", () => {
  it("키가 없으면 왜 필요한지 알려준다", () => {
    render(<ClaudeApiKeyField hasKey={false} onSave={vi.fn()} />);

    expect(screen.getByText(/Claude를 쓰려면 필요합니다/)).toBeInTheDocument();
  });

  it("키가 저장되어 있으면 그 사실만 알리고 키는 보여주지 않는다", () => {
    render(<ClaudeApiKeyField hasKey onSave={vi.fn()} />);

    expect(screen.getByText(/키가 저장되어 있습니다/)).toBeInTheDocument();
    expect(screen.getByLabelText("Claude API 키")).toHaveValue("");
  });

  it("입력한 키를 저장하고 입력란을 비운다", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<ClaudeApiKeyField hasKey={false} onSave={onSave} />);

    await userEvent.type(screen.getByLabelText("Claude API 키"), "sk-ant-test");
    await userEvent.click(screen.getByRole("button", { name: "키 저장" }));

    expect(onSave).toHaveBeenCalledWith("sk-ant-test");
    expect(screen.getByLabelText("Claude API 키")).toHaveValue("");
    expect(screen.getByRole("status")).toHaveTextContent("저장했습니다.");
  });

  it("비운 채 저장하면 키를 지워 달라는 뜻으로 빈 값을 넘긴다", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<ClaudeApiKeyField hasKey onSave={onSave} />);

    await userEvent.click(screen.getByRole("button", { name: "키 저장" }));

    expect(onSave).toHaveBeenCalledWith("");
  });

  it("저장에 실패하면 이유를 보여주고 입력한 키를 남겨 둔다", async () => {
    const onSave = vi.fn().mockRejectedValue("보안 저장소를 열 수 없습니다.");
    render(<ClaudeApiKeyField hasKey={false} onSave={onSave} />);

    await userEvent.type(screen.getByLabelText("Claude API 키"), "sk-ant-test");
    await userEvent.click(screen.getByRole("button", { name: "키 저장" }));

    expect(screen.getByRole("alert")).toHaveTextContent(
      "보안 저장소를 열 수 없습니다.",
    );
    expect(screen.getByLabelText("Claude API 키")).toHaveValue("sk-ant-test");
  });
});
