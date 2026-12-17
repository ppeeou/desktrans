// 설정 입력 폼.
//
// 화면에서 고치는 값은 "초안"으로만 들고 있다가 저장 버튼을 누를 때 `onSave`로 넘긴다.
// 실제 저장과 폴더 선택 창은 밖에서 받으므로, 이 컴포넌트는 Tauri 없이 테스트할 수 있다.

import { useCallback, useState, type FormEvent } from "react";
import {
  FONT_SIZE_RANGE_PX,
  type LlmProvider,
  type Settings,
  type WhisperModel,
} from "../lib/settings";
import { LlmChoiceField } from "./LlmChoiceField";
import "./settings.css";

const WHISPER_MODEL_LABELS: Record<WhisperModel, string> = {
  base: "base — 가장 빠름, 정확도 낮음",
  small: "small — 균형",
  "large-v3-turbo": "large-v3-turbo — 가장 정확함, 느린 PC에는 무거움",
};

type SaveResult =
  { kind: "none" } | { kind: "saved" } | { kind: "failed"; message: string };

interface SettingsFormProps {
  initialSettings: Settings;
  /** 저장에 실패하면 사용자에게 보여줄 메시지로 reject한다. */
  onSave: (settings: Settings) => Promise<void>;
  /** 폴더 선택 창을 띄운다. 취소하면 `null`. */
  onPickFolder: () => Promise<string | null>;
  /** 고를 수 있는 모델 이름들을 가져온다. 실패하면 보여줄 메시지로 reject한다. */
  loadModels: (provider: LlmProvider, ollamaUrl: string) => Promise<string[]>;
}

export function SettingsForm({
  initialSettings,
  onSave,
  onPickFolder,
  loadModels,
}: SettingsFormProps) {
  const [draft, setDraft] = useState(initialSettings);
  const [saveResult, setSaveResult] = useState<SaveResult>({ kind: "none" });

  // 모델 입력이 목록을 불러온 뒤 스스로 값을 고치기도 하므로, 그 시점의 최신 초안에 덧붙인다.
  const edit = useCallback((change: Partial<Settings>) => {
    setDraft((current) => ({ ...current, ...change }));
    setSaveResult({ kind: "none" });
  }, []);
  const editTranslation = useCallback(
    (translation: Settings["translation"]) => edit({ translation }),
    [edit],
  );
  const editSummary = useCallback(
    (summary: Settings["summary"]) => edit({ summary }),
    [edit],
  );

  const chooseFolder = async () => {
    const folder = await onPickFolder();
    if (folder !== null) edit({ outputDir: folder });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await onSave(draft);
      setSaveResult({ kind: "saved" });
    } catch (error) {
      setSaveResult({ kind: "failed", message: String(error) });
    }
  };

  return (
    <form className="settings" onSubmit={(event) => void submit(event)}>
      <fieldset>
        <legend>받아쓸 소리</legend>
        <label>
          <input
            type="checkbox"
            checked={draft.audio.captureSystemAudio}
            onChange={(event) =>
              edit({
                audio: {
                  ...draft.audio,
                  captureSystemAudio: event.target.checked,
                },
              })
            }
          />
          시스템 오디오 (회의 상대방, 영상)
        </label>
        <label>
          <input
            type="checkbox"
            checked={draft.audio.captureMicrophone}
            onChange={(event) =>
              edit({
                audio: {
                  ...draft.audio,
                  captureMicrophone: event.target.checked,
                },
              })
            }
          />
          마이크 (내 목소리)
        </label>
        <label>
          <input
            type="checkbox"
            checked={draft.audio.skipMicrophoneEcho}
            onChange={(event) =>
              edit({
                audio: {
                  ...draft.audio,
                  skipMicrophoneEcho: event.target.checked,
                },
              })
            }
          />
          스피커 소리가 마이크에 다시 잡힌 것은 기록하지 않기
        </label>
        <p className="settings__hint">
          스피커로 들으면 상대방의 말이 마이크로도 들어와 두 번 기록됩니다. 이를
          막아 주지만, 상대방과 동시에 한 내 말도 빠질 수 있습니다. 이어폰을
          쓴다면 꺼도 됩니다.
        </p>
      </fieldset>

      <label className="settings__field">
        음성 인식 모델
        <select
          value={draft.whisperModel}
          onChange={(event) =>
            edit({ whisperModel: event.target.value as WhisperModel })
          }
        >
          {Object.entries(WHISPER_MODEL_LABELS).map(([model, label]) => (
            <option key={model} value={model}>
              {label}
            </option>
          ))}
        </select>
      </label>

      <LlmChoiceField
        purpose="번역"
        hint="영어 발화를 한국어로 옮깁니다. 자막에 바로 쓰이므로 빠른 모델이 좋습니다."
        choice={draft.translation}
        ollamaUrl={draft.ollamaUrl}
        loadModels={loadModels}
        onChange={editTranslation}
      />

      <LlmChoiceField
        purpose="요약"
        hint="회의가 끝난 뒤 요약을 씁니다. 한 번만 쓰이므로 느려도 좋은 모델이 낫습니다."
        choice={draft.summary}
        ollamaUrl={draft.ollamaUrl}
        loadModels={loadModels}
        onChange={editSummary}
      />

      <label className="settings__field">
        Ollama 주소
        <input
          type="text"
          value={draft.ollamaUrl}
          onChange={(event) => edit({ ollamaUrl: event.target.value })}
        />
      </label>

      <div className="settings__field">
        회의록 저장 폴더
        <div className="settings__folder">
          <input
            type="text"
            aria-label="회의록 저장 폴더"
            readOnly
            value={draft.outputDir ?? "문서/desktrans (기본값)"}
          />
          <button type="button" onClick={() => void chooseFolder()}>
            폴더 선택
          </button>
        </div>
      </div>

      <label className="settings__field">
        자막 글자 크기 ({draft.overlay.fontSizePx}px)
        <input
          type="range"
          min={FONT_SIZE_RANGE_PX.min}
          max={FONT_SIZE_RANGE_PX.max}
          value={draft.overlay.fontSizePx}
          onChange={(event) =>
            edit({
              overlay: {
                ...draft.overlay,
                fontSizePx: Number(event.target.value),
              },
            })
          }
        />
      </label>

      <label className="settings__field">
        자막 배경 불투명도 ({Math.round(draft.overlay.backgroundOpacity * 100)}
        %)
        <input
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={draft.overlay.backgroundOpacity}
          onChange={(event) =>
            edit({
              overlay: {
                ...draft.overlay,
                backgroundOpacity: Number(event.target.value),
              },
            })
          }
        />
      </label>

      <div className="settings__actions">
        <button type="submit">저장</button>
        {saveResult.kind === "saved" && (
          <span role="status">저장했습니다.</span>
        )}
        {saveResult.kind === "failed" && (
          <span role="alert">{saveResult.message}</span>
        )}
      </div>
    </form>
  );
}
