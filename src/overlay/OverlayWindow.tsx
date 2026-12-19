// 자막 창. `Overlay`를 실제 설정, 번역 상태, 창 동작에 연결한다.

import { startDraggingWindow } from "../lib/ipc";
import { useSettings } from "../lib/useSettings";
import { Overlay } from "./Overlay";
import { useOverlay } from "./useOverlay";

export function OverlayWindow() {
  const settings = useSettings();
  const overlay = useOverlay();
  if (!settings) return null;

  return (
    <Overlay
      status={overlay.status}
      captions={overlay.captions}
      interim={overlay.interim}
      problem={overlay.problem}
      isFallingBehind={overlay.isFallingBehind}
      appearance={settings.overlay}
      onToggle={overlay.toggle}
      onDragStart={() => void startDraggingWindow()}
    />
  );
}
