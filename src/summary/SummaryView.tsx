// 회의가 끝난 뒤 보여주는 결과: 요약과, 회의록이 저장된 곳.
//
// 받은 값을 그리기만 한다. 결과를 가져오고 폴더를 여는 일은 `SummaryWindow`가 한다.

import type { FinishedMeeting } from "../lib/ipc";
import "./summary.css";

interface SummaryViewProps {
  /** 가장 최근에 끝난 회의. 아직 없으면 `null`. */
  meeting: FinishedMeeting | null;
  onOpenFolder: () => void;
}

export function SummaryView({ meeting, onOpenFolder }: SummaryViewProps) {
  if (meeting === null || meeting.kind === "nothingSaid") {
    return (
      <main className="summary">
        <p>아직 저장된 회의가 없습니다.</p>
      </main>
    );
  }

  if (meeting.kind === "failed") {
    return (
      <main className="summary">
        <h1>회의록을 저장하지 못했습니다</h1>
        <p role="alert">{meeting.message}</p>
      </main>
    );
  }

  return (
    <main className="summary">
      <h1>{meeting.title}</h1>
      <div className="summary__location">
        <span>{meeting.folderPath}</span>
        <button type="button" onClick={onOpenFolder}>
          폴더 열기
        </button>
      </div>

      {meeting.summary !== null && (
        // 요약은 마크다운 글이다. 꾸미지 않고 쓰인 그대로 보여준다.
        <pre className="summary__text">{meeting.summary}</pre>
      )}
      {meeting.summaryError !== null && (
        <p role="alert">
          요약은 쓰지 못했습니다. 회의록은 저장되어 있습니다. (
          {meeting.summaryError})
        </p>
      )}
    </main>
  );
}
