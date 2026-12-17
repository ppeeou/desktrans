// 모든 창이 같은 페이지를 불러오고, 창 이름에 따라 다른 화면을 그린다.
// 창 이름은 `src-tauri/tauri.conf.json`의 `label`과 같다.

import { OverlayWindow } from "./overlay/OverlayWindow";
import { SettingsWindow } from "./settings/SettingsWindow";
import { SummaryWindow } from "./summary/SummaryWindow";

export function App({ windowLabel }: { windowLabel: string }) {
  switch (windowLabel) {
    case "settings":
      return <SettingsWindow />;
    case "summary":
      return <SummaryWindow />;
    default:
      return <OverlayWindow />;
  }
}
