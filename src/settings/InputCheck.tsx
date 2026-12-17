// 입력 확인: 회의를 시작하기 전에 소리가 제대로 잡히는지 눈으로 보는 곳.
//
// 받은 값을 그리기만 한다. 실제 캡처 시작·중지와 레벨 수신은 `useInputCheck`가 한다.

import type { AudioOrigin } from "../lib/ipc";

const ORIGIN_LABELS: Record<AudioOrigin, string> = {
  systemAudio: "시스템 오디오",
  microphone: "마이크",
};

interface InputCheckProps {
  /** 확인할 소스들. 저장된 설정에서 켜 둔 것만 넘긴다. */
  origins: AudioOrigin[];
  isRunning: boolean;
  /** 소스별 현재 소리 크기(0~1). 아직 값이 오지 않은 소스는 없다. */
  levels: Partial<Record<AudioOrigin, number>>;
  error: string | null;
  onStart: () => void;
  onStop: () => void;
}

export function InputCheck({
  origins,
  isRunning,
  levels,
  error,
  onStart,
  onStop,
}: InputCheckProps) {
  return (
    <fieldset>
      <legend>입력 확인</legend>
      <p className="settings__hint">
        저장된 설정대로 소리를 받아 봅니다. 영상을 틀거나 말을 했을 때 막대가
        움직이면 정상입니다.
      </p>

      {isRunning &&
        origins.map((origin) => (
          <label key={origin} className="settings__level">
            {ORIGIN_LABELS[origin]}
            <meter min={0} max={1} value={levels[origin] ?? 0} />
          </label>
        ))}

      <div className="settings__actions">
        <button type="button" onClick={isRunning ? onStop : onStart}>
          {isRunning ? "입력 확인 중지" : "입력 확인 시작"}
        </button>
        {error !== null && <span role="alert">{error}</span>}
      </div>
    </fieldset>
  );
}
