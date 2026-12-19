import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { WhisperModelLibrary } from "../lib/ipc";
import type { WhisperModel } from "../lib/settings";
import { WhisperModelField, type WhisperModelFiles } from "./WhisperModelField";

/** small만 받아 둔 상태. */
const smallInstalled: WhisperModelLibrary = {
  models: [
    { model: "base", downloadBytes: 147_951_465, installedBytes: null },
    { model: "small", downloadBytes: 487_601_967, installedBytes: 487_601_967 },
    {
      model: "large-v3-turbo",
      downloadBytes: 574_041_195,
      installedBytes: null,
    },
  ],
  inUse: null,
  downloading: null,
};

function renderField(
  changes: Partial<WhisperModelFiles> & { selected?: WhisperModel } = {},
) {
  const { selected = "small", ...fileChanges } = changes;
  const files: WhisperModelFiles = {
    library: smallInstalled,
    downloads: {},
    importing: null,
    error: null,
    download: vi.fn(),
    remove: vi.fn(),
    importFile: vi.fn(),
    openFolder: vi.fn(),
    ...fileChanges,
  };
  const onSelect = vi.fn();
  const onDownloadUrlChange = vi.fn();
  render(
    <WhisperModelField
      selected={selected}
      onSelect={onSelect}
      downloadUrl=""
      onDownloadUrlChange={onDownloadUrlChange}
      files={files}
    />,
  );
  return { files, onSelect, onDownloadUrlChange };
}

/** 그 모델의 이름, 상태, 버튼이 들어 있는 줄. */
function rowOf(model: WhisperModel): HTMLElement {
  const row = screen
    .getByRole("radio", { name: new RegExp(`^${model} —`) })
    .closest(".settings__model");
  if (!(row instanceof HTMLElement)) throw new Error(`${model} 줄이 없다`);
  return row;
}

describe("WhisperModelField", () => {
  it("모델마다 받아 두었는지와 크기를 보여준다", () => {
    renderField();

    expect(rowOf("base")).toHaveTextContent("아직 받지 않음 · 148MB");
    expect(rowOf("small")).toHaveTextContent("받아 둠 · 488MB");
    expect(rowOf("large-v3-turbo")).toHaveTextContent("아직 받지 않음 · 574MB");
  });

  it("고른 모델을 표시하고, 다른 모델을 고르면 알린다", async () => {
    const { onSelect } = renderField({ selected: "small" });

    expect(screen.getByRole("radio", { name: /^small —/ })).toBeChecked();
    await userEvent.click(screen.getByRole("radio", { name: /^base —/ }));

    expect(onSelect).toHaveBeenCalledWith("base");
  });

  it("고른 모델을 아직 받지 않았으면 언제 얼마나 받는지 미리 알려준다", () => {
    renderField({ selected: "large-v3-turbo" });

    expect(
      screen.getByText(/번역을 시작할 때 574MB를 내려받으며/),
    ).toBeInTheDocument();
  });

  it("고른 모델을 받아 두었으면 내려받는다는 안내를 하지 않는다", () => {
    renderField({ selected: "small" });

    expect(screen.queryByText(/번역을 시작할 때/)).not.toBeInTheDocument();
  });

  it("지금 번역에 쓰이는 모델을 표시하고, 고른 모델과 다르면 언제 바뀌는지 알려준다", () => {
    renderField({
      selected: "base",
      library: { ...smallInstalled, inUse: "small" },
    });

    expect(rowOf("small")).toHaveTextContent("사용 중");
    expect(rowOf("base")).not.toHaveTextContent("사용 중");
    expect(
      screen.getByText(/지금 번역은 small 모델로 돌고 있습니다/),
    ).toBeInTheDocument();
  });

  it("받지 않은 모델은 미리 내려받을 수 있다", async () => {
    const { files } = renderField();

    await userEvent.click(
      screen.getByRole("button", { name: "base 내려받기" }),
    );

    expect(files.download).toHaveBeenCalledWith("base");
  });

  it("받지 않은 모델은 따로 받은 파일에서 가져올 수 있다", async () => {
    const { files } = renderField();

    await userEvent.click(
      screen.getByRole("button", { name: "base 파일에서 가져오기" }),
    );

    expect(files.importFile).toHaveBeenCalledWith("base");
  });

  it("내려받는 동안 진행률을 보여주고, 다른 파일 작업은 막는다", () => {
    renderField({
      downloads: {
        base: { downloadedBytes: 37_000_000, totalBytes: 148_000_000 },
      },
    });

    expect(rowOf("base")).toHaveTextContent("내려받는 중 25% (37MB / 148MB)");
    expect(
      screen.queryByRole("button", { name: "base 내려받기" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "large-v3-turbo 내려받기" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "small 삭제" })).toBeDisabled();
  });

  it("전체 크기를 아직 모르면 받은 양만 보여준다", () => {
    renderField({
      downloads: { base: { downloadedBytes: 37_000_000, totalBytes: null } },
    });

    expect(rowOf("base")).toHaveTextContent("내려받는 중 (37MB)");
  });

  it("파일에서 가져오는 동안 그렇다고 알린다", () => {
    renderField({ importing: "base" });

    expect(rowOf("base")).toHaveTextContent("파일에서 가져오는 중…");
  });

  it("받아 둔 모델은 한 번 더 확인한 뒤에 지운다", async () => {
    const { files } = renderField();

    await userEvent.click(screen.getByRole("button", { name: "small 삭제" }));
    expect(files.remove).not.toHaveBeenCalled();

    await userEvent.click(
      screen.getByRole("button", { name: "small 정말 삭제" }),
    );
    expect(files.remove).toHaveBeenCalledWith("small");
  });

  it("삭제를 취소하면 지우지 않는다", async () => {
    const { files } = renderField();

    await userEvent.click(screen.getByRole("button", { name: "small 삭제" }));
    await userEvent.click(
      within(rowOf("small")).getByRole("button", { name: "취소" }),
    );

    expect(files.remove).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "small 삭제" })).toBeEnabled();
  });

  it("번역에 쓰는 중인 모델은 지울 수 없다", () => {
    renderField({ library: { ...smallInstalled, inUse: "small" } });

    expect(screen.getByRole("button", { name: "small 삭제" })).toBeDisabled();
  });

  it("파일 작업이 실패하면 이유를 보여준다", () => {
    renderField({ error: "모델을 내려받을 수 없습니다: 연결할 수 없음" });

    expect(screen.getByRole("alert")).toHaveTextContent(
      "모델을 내려받을 수 없습니다: 연결할 수 없음",
    );
  });

  it("상태를 불러오는 동안에는 파일을 바꾸는 버튼을 막아 둔다", () => {
    renderField({ library: null });

    expect(rowOf("base")).toHaveTextContent("확인 중…");
    expect(
      screen.getByRole("button", { name: "base 내려받기" }),
    ).toBeDisabled();
  });

  it("내려받는 주소를 고치면 알린다", async () => {
    const { onDownloadUrlChange } = renderField();

    await userEvent.click(screen.getByLabelText("모델을 내려받는 주소"));
    await userEvent.paste("https://mirror.example.com/whisper");

    expect(onDownloadUrlChange).toHaveBeenCalledWith(
      "https://mirror.example.com/whisper",
    );
  });

  it("모델 폴더를 열 수 있다", async () => {
    const { files } = renderField();

    await userEvent.click(
      screen.getByRole("button", { name: "모델 폴더 열기" }),
    );

    expect(files.openFolder).toHaveBeenCalledOnce();
  });
});
