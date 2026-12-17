import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { FinishedMeeting } from "../lib/ipc";
import { SummaryView } from "./SummaryView";

const savedMeeting: FinishedMeeting = {
  kind: "saved",
  folderPath: "/Users/me/Documents/desktrans/2026-12-17_1432_출시 일정 회의",
  title: "출시 일정 회의",
  summary: "# 출시 일정 회의\n\n금요일에 출시하기로 했다.",
  summaryError: null,
};

describe("SummaryView", () => {
  it("끝난 회의가 없으면 그렇다고 알린다", () => {
    render(<SummaryView meeting={null} onOpenFolder={vi.fn()} />);

    expect(
      screen.getByText("아직 저장된 회의가 없습니다."),
    ).toBeInTheDocument();
  });

  it("저장된 회의의 제목, 위치, 요약을 보여준다", () => {
    render(<SummaryView meeting={savedMeeting} onOpenFolder={vi.fn()} />);

    expect(
      screen.getByRole("heading", { name: "출시 일정 회의" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        "/Users/me/Documents/desktrans/2026-12-17_1432_출시 일정 회의",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText(/금요일에 출시하기로 했다\./)).toBeInTheDocument();
  });

  it("폴더 열기 버튼을 누르면 폴더를 열어 달라고 요청한다", async () => {
    const onOpenFolder = vi.fn();
    render(<SummaryView meeting={savedMeeting} onOpenFolder={onOpenFolder} />);

    await userEvent.click(screen.getByRole("button", { name: "폴더 열기" }));

    expect(onOpenFolder).toHaveBeenCalledOnce();
  });

  it("요약에 실패했어도 회의록은 저장되어 있음을 알린다", () => {
    render(
      <SummaryView
        meeting={{
          ...savedMeeting,
          title: "회의",
          summary: null,
          summaryError: "Claude API 키가 없습니다. 설정에서 입력해 주세요.",
        }}
        onOpenFolder={vi.fn()}
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent(
      "회의록은 저장되어 있습니다.",
    );
    expect(screen.getByRole("alert")).toHaveTextContent(
      "Claude API 키가 없습니다.",
    );
    expect(
      screen.getByRole("button", { name: "폴더 열기" }),
    ).toBeInTheDocument();
  });

  it("회의록을 저장하지 못했으면 이유를 보여준다", () => {
    render(
      <SummaryView
        meeting={{ kind: "failed", message: "디스크에 공간이 없습니다." }}
        onOpenFolder={vi.fn()}
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent(
      "디스크에 공간이 없습니다.",
    );
  });
});
