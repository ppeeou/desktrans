// 항상 위에 떠 있는 자막.
//
// 받은 값을 그리기만 하는 컴포넌트다. 자막이 어디서 오는지, 창을 어떻게 옮기는지는
// 모른다. 그 연결은 `OverlayWindow`가 한다.

import type { AudioOrigin, ListeningStatus } from "../lib/ipc";
import type { OverlaySettings } from "../lib/settings";
import type { Caption, Problem } from "../state/overlay";
import "./overlay.css";

interface OverlayProps {
  status: ListeningStatus;
  captions: Caption[];
  /** 소스별로, 말하는 중이라 아직 바뀔 수 있는 글. */
  interim: Partial<Record<AudioOrigin, string>>;
  /** 사용자에게 보여줄 문제. 없으면 `null`. */
  problem: Problem | null;
  /** 받아쓰기가 소리를 따라가지 못해 자막이 늦어지고 있는지. */
  isFallingBehind: boolean;
  appearance: OverlaySettings;
  /** 켜기/끄기 버튼을 누르면 호출된다. */
  onToggle: () => void;
  /** 자막 위에서 마우스를 누르면 호출된다. 창을 끌어 옮기는 데 쓴다. */
  onDragStart: () => void;
}

export function Overlay({
  status,
  captions,
  interim,
  problem,
  isFallingBehind,
  appearance,
  onToggle,
  onDragStart,
}: OverlayProps) {
  const isOff = status.kind === "off";
  // 회의록을 정리하는 동안에는 켤 수도 끌 수도 없다.
  const isFinishing = status.kind === "finishing";
  const interimTexts = Object.entries(interim);
  const hasNothingToShow = captions.length === 0 && interimTexts.length === 0;

  return (
    <div
      className="overlay"
      style={{
        fontSize: `${appearance.fontSizePx}px`,
        backgroundColor: `rgba(0, 0, 0, ${appearance.backgroundOpacity})`,
      }}
      onMouseDown={onDragStart}
    >
      <button
        type="button"
        className={`overlay__toggle ${isOff ? "" : "overlay__toggle--on"}`}
        disabled={isFinishing}
        onClick={onToggle}
        // 버튼을 누를 때는 창이 끌려가지 않게 한다.
        onMouseDown={(event) => event.stopPropagation()}
      >
        {isOff ? "켜기" : isFinishing ? "정리 중" : "끄기"}
      </button>

      {captions.map((caption) => (
        <CaptionLines key={caption.id} caption={caption} />
      ))}
      {interimTexts.map(([origin, text]) => (
        // 아직 바뀔 수 있는 글은 흐리게 보여, 확정된 자막과 구별한다.
        <p key={origin} className="overlay__interim">
          {text}
        </p>
      ))}
      {(hasNothingToShow || isFinishing) && (
        <p className="overlay__notice">{noticeFor(status)}</p>
      )}
      {isFallingBehind && (
        <p className="overlay__warning" role="status">
          음성 인식이 말을 따라가지 못해 자막이 늦어지고 있습니다. 설정에서 더
          가벼운 음성 인식 모델을 골라 보세요.
        </p>
      )}
      {problem !== null && (
        <p className="overlay__error" role="alert">
          {problem.about === "translation" ? "번역 안 됨: " : ""}
          {problem.message}
        </p>
      )}
    </div>
  );
}

/** 번역이 있으면 원문은 작게 번역은 크게, 없으면 원문만 크게 보여준다. */
function CaptionLines({ caption }: { caption: Caption }) {
  if (caption.translation === null) {
    return <p className="overlay__main-line">{caption.original}</p>;
  }
  return (
    <div>
      <p className="overlay__original">{caption.original}</p>
      <p className="overlay__main-line">{caption.translation}</p>
    </div>
  );
}

/** 지금 무슨 일이 일어나고 있는지 알려주는 문구. 자막이 아직 없을 때와 정리 중일 때 보여준다. */
function noticeFor(status: ListeningStatus): string {
  switch (status.kind) {
    case "off":
      return "꺼져 있음";
    case "downloadingModel":
      return `음성 인식 모델 내려받는 중${percentText(status)}`;
    case "loadingModel":
      return "음성 인식 모델 준비 중";
    case "on":
      return "듣는 중…";
    case "finishing":
      return "회의록 정리 중…";
  }
}

function percentText(progress: {
  downloadedBytes: number;
  totalBytes: number | null;
}): string {
  if (progress.totalBytes === null || progress.totalBytes === 0) return "";
  const percent = Math.floor(
    (progress.downloadedBytes / progress.totalBytes) * 100,
  );
  return ` ${percent}%`;
}
