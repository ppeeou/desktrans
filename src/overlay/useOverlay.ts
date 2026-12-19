import { useEffect, useReducer } from "react";
import {
  getListeningStatus,
  onInterim,
  onListeningFailed,
  onListeningStatus,
  onTranscriptionFailed,
  onTranscriptionPace,
  onTranslation,
  onTranslationFailed,
  onUtterance,
  onUtterancesMerged,
  startListening,
  stopListening,
} from "../lib/ipc";
import {
  initialOverlayState,
  overlayReducer,
  type OverlayState,
} from "../state/overlay";

/**
 * 자막 창의 상태와, 번역을 켜고 끄는 함수를 돌려준다.
 *
 * Rust에서 오는 이벤트를 `overlayReducer`에 넣는 연결만 한다.
 * 상태가 어떻게 바뀌는지는 `state/overlay.ts`에 있다.
 */
export function useOverlay(): OverlayState & { toggle: () => void } {
  const [state, dispatch] = useReducer(overlayReducer, initialOverlayState);

  useEffect(() => {
    const subscriptions = [
      onListeningStatus((status) =>
        dispatch({ type: "statusChanged", status }),
      ),
      onUtterance((utterance) =>
        dispatch({ type: "utteranceHeard", utterance }),
      ),
      onUtterancesMerged(({ replacedIds, sentence }) =>
        dispatch({ type: "utterancesMerged", replacedIds, sentence }),
      ),
      onInterim(({ origin, text }) =>
        dispatch({ type: "interimUpdated", origin, text }),
      ),
      onListeningFailed((message) =>
        dispatch({ type: "failed", about: "listening", message }),
      ),
      onTranscriptionFailed((message) =>
        dispatch({ type: "failed", about: "listening", message }),
      ),
      onTranscriptionPace((isBehind) =>
        dispatch({ type: "paceChanged", isBehind }),
      ),
      onTranslation(({ utteranceId, text }) =>
        dispatch({ type: "translationUpdated", utteranceId, text }),
      ),
      onTranslationFailed((message) =>
        dispatch({ type: "failed", about: "translation", message }),
      ),
    ];
    // 창이 열리기 전에 이미 켜져 있었을 수 있다.
    void getListeningStatus().then((status) =>
      dispatch({ type: "statusChanged", status }),
    );

    return () => {
      for (const subscription of subscriptions) {
        void subscription.then((unsubscribe) => unsubscribe());
      }
    };
  }, []);

  const toggle = () => {
    switch (state.status.kind) {
      case "off":
        startListening().catch((error: unknown) =>
          dispatch({
            type: "failed",
            about: "listening",
            message: String(error),
          }),
        );
        break;
      case "finishing":
        // 회의록을 정리하는 중에는 기다린다.
        break;
      default:
        void stopListening();
    }
  };

  return { ...state, toggle };
}
