import { useEffect, useState } from "react";
import {
  onAudioLevel,
  onInputCheckStopped,
  startInputCheck,
  stopInputCheck,
  type AudioOrigin,
} from "../lib/ipc";

export interface InputCheckState {
  isRunning: boolean;
  /** 소스별 가장 최근 소리 크기(0~1). */
  levels: Partial<Record<AudioOrigin, number>>;
  /** 시작하지 못했을 때 사용자에게 보여줄 메시지. */
  error: string | null;
  start: () => Promise<void>;
  stop: () => Promise<void>;
}

const NOT_RUNNING = { isRunning: false, levels: {}, error: null };

/** 입력 확인의 시작·중지와, 그동안 들어오는 소리 크기를 관리한다. */
export function useInputCheck(): InputCheckState {
  const [state, setState] =
    useState<Pick<InputCheckState, "isRunning" | "levels" | "error">>(
      NOT_RUNNING,
    );

  useEffect(() => {
    const levelSubscription = onAudioLevel(({ origin, level }) =>
      setState((current) =>
        // 중지한 직후에 늦게 도착한 값은 버린다.
        current.isRunning
          ? { ...current, levels: { ...current.levels, [origin]: level } }
          : current,
      ),
    );
    const stoppedSubscription = onInputCheckStopped(() =>
      setState(NOT_RUNNING),
    );

    return () => {
      void levelSubscription.then((unsubscribe) => unsubscribe());
      void stoppedSubscription.then((unsubscribe) => unsubscribe());
      // 화면이 사라지면 마이크를 쥐고 있을 이유가 없다.
      void stopInputCheck();
    };
  }, []);

  const start = async () => {
    try {
      await startInputCheck();
      setState({ isRunning: true, levels: {}, error: null });
    } catch (error) {
      setState({ ...NOT_RUNNING, error: String(error) });
    }
  };

  const stop = async () => {
    await stopInputCheck();
    setState(NOT_RUNNING);
  };

  return { ...state, start, stop };
}
