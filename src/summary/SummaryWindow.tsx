// 요약 창. `SummaryView`를 실제 회의 결과와 폴더 열기 명령에 연결한다.

import { useEffect, useState } from "react";
import {
  getLastMeeting,
  onMeetingFinished,
  openLastMeetingFolder,
  type FinishedMeeting,
} from "../lib/ipc";
import { SummaryView } from "./SummaryView";

export function SummaryWindow() {
  const [meeting, setMeeting] = useState<FinishedMeeting | null>(null);

  useEffect(() => {
    const subscription = onMeetingFinished(setMeeting);
    // 이 창이 화면을 다 그리기 전에 회의가 끝났을 수 있다.
    void getLastMeeting().then((last) => {
      if (last !== null) setMeeting(last);
    });
    return () => {
      void subscription.then((unsubscribe) => unsubscribe());
    };
  }, []);

  return (
    <SummaryView
      meeting={meeting}
      onOpenFolder={() => void openLastMeetingFolder()}
    />
  );
}
