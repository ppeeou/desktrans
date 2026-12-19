// 설정 창. 화면 컴포넌트들을 실제 저장 명령, 폴더 선택 창, 오디오 캡처에 연결한다.

import { useEffect, useState } from "react";
import {
  hasClaudeApiKey,
  listModels,
  pickFolder,
  saveSettings,
  setClaudeApiKey,
  type AudioOrigin,
} from "../lib/ipc";
import type { AudioSettings } from "../lib/settings";
import { useSettings } from "../lib/useSettings";
import { ClaudeApiKeyField } from "./ClaudeApiKeyField";
import { InputCheck } from "./InputCheck";
import { SettingsForm } from "./SettingsForm";
import { useInputCheck } from "./useInputCheck";
import { useWhisperModels } from "./useWhisperModels";

export function SettingsWindow() {
  const settings = useSettings();
  const inputCheck = useInputCheck();
  const claudeApiKey = useClaudeApiKey();
  const whisperModelFiles = useWhisperModels();
  if (!settings) return null;

  return (
    <main className="settings-window">
      <SettingsForm
        initialSettings={settings}
        onSave={saveSettings}
        onPickFolder={pickFolder}
        loadModels={listModels}
        whisperModelFiles={whisperModelFiles}
      />
      <ClaudeApiKeyField
        hasKey={claudeApiKey.isStored}
        onSave={claudeApiKey.save}
      />
      <InputCheck
        origins={enabledOrigins(settings.audio)}
        isRunning={inputCheck.isRunning}
        levels={inputCheck.levels}
        error={inputCheck.error}
        onStart={() => void inputCheck.start()}
        onStop={() => void inputCheck.stop()}
      />
    </main>
  );
}

/** Claude API 키가 저장되어 있는지와, 키를 저장하는 함수. */
function useClaudeApiKey() {
  const [isStored, setIsStored] = useState(false);

  useEffect(() => {
    void hasClaudeApiKey().then(setIsStored);
  }, []);

  const save = async (key: string) => {
    await setClaudeApiKey(key);
    setIsStored(await hasClaudeApiKey());
  };

  return { isStored, save };
}

function enabledOrigins(audio: AudioSettings): AudioOrigin[] {
  const origins: AudioOrigin[] = [];
  if (audio.captureSystemAudio) origins.push("systemAudio");
  if (audio.captureMicrophone) origins.push("microphone");
  return origins;
}
