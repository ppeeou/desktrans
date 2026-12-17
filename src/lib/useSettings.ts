import { useEffect, useState } from "react";
import { getSettings, onSettingsChanged } from "./ipc";
import type { Settings } from "./settings";

/**
 * 현재 설정을 돌려주고, 다른 창에서 설정을 저장하면 자동으로 갱신한다.
 * 아직 불러오는 중이면 `null`.
 */
export function useSettings(): Settings | null {
  const [settings, setSettings] = useState<Settings | null>(null);

  useEffect(() => {
    let isMounted = true;
    const applyIfMounted = (latest: Settings) => {
      if (isMounted) setSettings(latest);
    };

    void getSettings().then(applyIfMounted);
    const subscription = onSettingsChanged(applyIfMounted);

    return () => {
      isMounted = false;
      void subscription.then((unsubscribe) => unsubscribe());
    };
  }, []);

  return settings;
}
