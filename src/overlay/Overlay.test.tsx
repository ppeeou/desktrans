import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import { Overlay } from "./Overlay";

type OverlayProps = ComponentProps<typeof Overlay>;

/** 꺼져 있고 자막이 없는 기본 모습에서, 테스트마다 필요한 값만 바꿔 그린다. */
function renderOverlay(changes: Partial<OverlayProps> = {}) {
  const props: OverlayProps = {
    status: { kind: "off" },
    captions: [],
    interim: {},
    problem: null,
    isFallingBehind: false,
    appearance: { fontSizePx: 30, backgroundOpacity: 0.5 },
    onToggle: vi.fn(),
    onDragStart: vi.fn(),
    ...changes,
  };
  return { ...render(<Overlay {...props} />), props };
}

describe("Overlay", () => {
  it("꺼져 있으면 그렇다고 알리고 켜기 버튼을 보여준다", () => {
    renderOverlay();

    expect(screen.getByText("꺼져 있음")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "켜기" })).toBeInTheDocument();
  });

  it("모델을 내려받는 동안 진행률을 보여준다", () => {
    renderOverlay({
      status: {
        kind: "downloadingModel",
        downloadedBytes: 43,
        totalBytes: 100,
      },
    });

    expect(
      screen.getByText("음성 인식 모델 내려받는 중 43%"),
    ).toBeInTheDocument();
  });

  it("전체 크기를 모르면 진행률 없이 내려받는 중임만 알린다", () => {
    renderOverlay({
      status: {
        kind: "downloadingModel",
        downloadedBytes: 43,
        totalBytes: null,
      },
    });

    expect(screen.getByText("음성 인식 모델 내려받는 중")).toBeInTheDocument();
  });

  it("켜져 있고 아직 들린 말이 없으면 듣는 중임을 알린다", () => {
    renderOverlay({ status: { kind: "on" } });

    expect(screen.getByText("듣는 중…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "끄기" })).toBeInTheDocument();
  });

  it("회의록을 정리하는 동안에는 그렇다고 알리고 버튼을 막는다", () => {
    renderOverlay({
      status: { kind: "finishing" },
      captions: [
        {
          id: 1,
          origin: "systemAudio",
          original: "Goodbye.",
          translation: "안녕히 가세요.",
        },
      ],
    });

    expect(screen.getByText("회의록 정리 중…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "정리 중" })).toBeDisabled();
    // 마지막 자막은 그대로 보여준다.
    expect(screen.getByText("안녕히 가세요.")).toBeInTheDocument();
  });

  it("번역이 있는 자막은 원문과 번역을 함께 보여준다", () => {
    renderOverlay({
      status: { kind: "on" },
      captions: [
        {
          id: 1,
          origin: "systemAudio",
          original: "Let's get started.",
          translation: "시작하죠.",
        },
      ],
    });

    expect(screen.getByText("Let's get started.")).toBeInTheDocument();
    expect(screen.getByText("시작하죠.")).toBeInTheDocument();
    expect(screen.queryByText("듣는 중…")).not.toBeInTheDocument();
  });

  it("번역이 없는 자막은 원문만 보여준다", () => {
    renderOverlay({
      status: { kind: "on" },
      captions: [
        {
          id: 1,
          origin: "microphone",
          original: "네, 알겠습니다.",
          translation: null,
        },
      ],
    });

    expect(screen.getByText("네, 알겠습니다.")).toBeInTheDocument();
  });

  it("말하는 중인 글을 확정된 자막 아래에 보여준다", () => {
    renderOverlay({
      status: { kind: "on" },
      captions: [
        {
          id: 1,
          origin: "systemAudio",
          original: "Good morning everyone.",
          translation: "좋은 아침입니다.",
        },
      ],
      interim: { systemAudio: "Let's get started with" },
    });

    expect(screen.getByText("좋은 아침입니다.")).toBeInTheDocument();
    expect(screen.getByText("Let's get started with")).toBeInTheDocument();
  });

  it("자막 없이 말하는 중인 글만 있어도 '듣는 중' 대신 그 글을 보여준다", () => {
    renderOverlay({
      status: { kind: "on" },
      interim: { systemAudio: "Good morning" },
    });

    expect(screen.getByText("Good morning")).toBeInTheDocument();
    expect(screen.queryByText("듣는 중…")).not.toBeInTheDocument();
  });

  it("번역 문제는 번역이 안 되는 이유임을 밝혀 알려준다", () => {
    renderOverlay({
      problem: {
        about: "translation",
        message: "Claude API 키가 없습니다. 설정에서 입력해 주세요.",
      },
    });

    expect(screen.getByRole("alert")).toHaveTextContent(
      "번역 안 됨: Claude API 키가 없습니다. 설정에서 입력해 주세요.",
    );
  });

  it("그 밖의 문제는 메시지를 그대로 알려준다", () => {
    renderOverlay({
      problem: {
        about: "listening",
        message: "마이크 장치를 찾을 수 없습니다.",
      },
    });

    expect(screen.getByRole("alert")).toHaveTextContent(
      /^마이크 장치를 찾을 수 없습니다\.$/,
    );
  });

  it("받아쓰기가 뒤처지면 더 가벼운 모델을 권한다", () => {
    renderOverlay({ status: { kind: "on" }, isFallingBehind: true });

    expect(screen.getByRole("status")).toHaveTextContent(
      "더 가벼운 음성 인식 모델을 골라 보세요.",
    );
  });

  it("받아쓰기가 제때 되고 있으면 지연 안내를 보여주지 않는다", () => {
    renderOverlay({ status: { kind: "on" } });

    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("설정한 글자 크기와 배경 불투명도를 적용한다", () => {
    const { container } = renderOverlay();

    expect(container.firstChild).toHaveStyle({
      fontSize: "30px",
      backgroundColor: "rgba(0, 0, 0, 0.5)",
    });
  });

  it("버튼을 누르면 켜기/끄기를 요청하고, 창은 끌려가지 않는다", async () => {
    const { props } = renderOverlay();

    await userEvent.click(screen.getByRole("button", { name: "켜기" }));

    expect(props.onToggle).toHaveBeenCalledOnce();
    expect(props.onDragStart).not.toHaveBeenCalled();
  });

  it("자막 위에서 마우스를 누르면 창 끌기를 시작한다", async () => {
    const { props } = renderOverlay();

    await userEvent.pointer({
      keys: "[MouseLeft>]",
      target: screen.getByText("꺼져 있음"),
    });

    expect(props.onDragStart).toHaveBeenCalledOnce();
  });
});
