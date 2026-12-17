import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { InputCheck } from "./InputCheck";

const idle = {
  origins: ["systemAudio", "microphone"] as const,
  isRunning: false,
  levels: {},
  error: null,
  onStart: vi.fn(),
  onStop: vi.fn(),
};

describe("InputCheck", () => {
  it("시작 전에는 시작 버튼만 있고 막대는 없다", () => {
    render(<InputCheck {...idle} origins={[...idle.origins]} />);

    expect(
      screen.getByRole("button", { name: "입력 확인 시작" }),
    ).toBeInTheDocument();
    expect(screen.queryByRole("meter")).not.toBeInTheDocument();
  });

  it("시작 버튼을 누르면 시작을 요청한다", async () => {
    const onStart = vi.fn();
    render(
      <InputCheck {...idle} origins={[...idle.origins]} onStart={onStart} />,
    );

    await userEvent.click(
      screen.getByRole("button", { name: "입력 확인 시작" }),
    );

    expect(onStart).toHaveBeenCalledOnce();
  });

  it("진행 중에는 소스마다 현재 소리 크기를 막대로 보여준다", () => {
    render(
      <InputCheck
        {...idle}
        origins={[...idle.origins]}
        isRunning
        levels={{ systemAudio: 0.8 }}
      />,
    );

    expect(screen.getByLabelText("시스템 오디오")).toHaveValue(0.8);
    // 아직 값이 오지 않은 소스는 0으로 보여준다.
    expect(screen.getByLabelText("마이크")).toHaveValue(0);
  });

  it("설정에서 꺼 둔 소스의 막대는 보여주지 않는다", () => {
    render(<InputCheck {...idle} origins={["systemAudio"]} isRunning />);

    expect(screen.getByLabelText("시스템 오디오")).toBeInTheDocument();
    expect(screen.queryByLabelText("마이크")).not.toBeInTheDocument();
  });

  it("진행 중에 버튼을 누르면 중지를 요청한다", async () => {
    const onStop = vi.fn();
    render(
      <InputCheck
        {...idle}
        origins={[...idle.origins]}
        isRunning
        onStop={onStop}
      />,
    );

    await userEvent.click(
      screen.getByRole("button", { name: "입력 확인 중지" }),
    );

    expect(onStop).toHaveBeenCalledOnce();
  });

  it("시작하지 못한 이유를 보여준다", () => {
    render(
      <InputCheck
        {...idle}
        origins={[...idle.origins]}
        error="마이크 장치를 찾을 수 없습니다."
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent(
      "마이크 장치를 찾을 수 없습니다.",
    );
  });
});
