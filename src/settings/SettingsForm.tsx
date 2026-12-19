// 설정 입력 폼.
//
// 저장 버튼이 없다. 값을 고치면 곧바로 `onSave`로 넘겨 저장한다. 고르기만 하고 저장을
// 잊어 설정이 적용되지 않는 일을 막기 위해서다.
// 실제 저장과 폴더 선택 창은 밖에서 받으므로, 이 컴포넌트는 Tauri 없이 테스트할 수 있다.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  FONT_SIZE_RANGE_PX,
  type LlmProvider,
  type Settings,
} from "../lib/settings";
import { LlmChoiceField } from "./LlmChoiceField";
import { WhisperModelField, type WhisperModelFiles } from "./WhisperModelField";
import "./settings.css";

type SaveResult =
  { kind: "none" } | { kind: "saved" } | { kind: "failed"; message: string };

/**
 * 저장해도 되는 상태인지. 서비스를 막 바꿔 모델 목록을 불러오는 동안에는 고른 모델이
 * 잠깐 비어 있는데, 그 순간의 값은 저장하지 않는다.
 */
function isComplete(settings: Settings): boolean {
  return settings.translation.model !== "" && settings.summary.model !== "";
}

interface SettingsFormProps {
  initialSettings: Settings;
  /** 저장에 실패하면 사용자에게 보여줄 메시지로 reject한다. */
  onSave: (settings: Settings) => Promise<void>;
  /** 폴더 선택 창을 띄운다. 취소하면 `null`. */
  onPickFolder: () => Promise<string | null>;
  /** 고를 수 있는 모델 이름들을 가져온다. 실패하면 보여줄 메시지로 reject한다. */
  loadModels: (provider: LlmProvider, ollamaUrl: string) => Promise<string[]>;
  /** 음성 인식 모델 파일들의 상태와, 받기·지우기·가져오기 동작. */
  whisperModelFiles: WhisperModelFiles;
}

export function SettingsForm({
  initialSettings,
  onSave,
  onPickFolder,
  loadModels,
  whisperModelFiles,
}: SettingsFormProps) {
  const [draft, setDraft] = useState(initialSettings);
  const [saveResult, setSaveResult] = useState<SaveResult>({ kind: "none" });

  // 모델 입력이 목록을 불러온 뒤 스스로 값을 고치기도 하므로, 그 시점의 최신 초안에 덧붙인다.
  const edit = useCallback((change: Partial<Settings>) => {
    setDraft((current) => ({ ...current, ...change }));
  }, []);
  const editTranslation = useCallback(
    (translation: Settings["translation"]) => edit({ translation }),
    [edit],
  );
  const editSummary = useCallback(
    (summary: Settings["summary"]) => edit({ summary }),
    [edit],
  );

  // 값이 바뀔 때마다 저장한다. 마지막으로 저장을 맡긴 값을 기억해, 같은 값을 다시 보내지 않는다.
  const lastSubmitted = useRef(initialSettings);
  useEffect(() => {
    if (draft === lastSubmitted.current || !isComplete(draft)) return;
    lastSubmitted.current = draft;
    onSave(draft)
      .then(() => setSaveResult({ kind: "saved" }))
      .catch((error: unknown) =>
        setSaveResult({ kind: "failed", message: String(error) }),
      );
  }, [draft, onSave]);

  const chooseFolder = async () => {
    const folder = await onPickFolder();
    if (folder !== null) edit({ outputDir: folder });
  };

  return (
    <form className="settings" onSubmit={(event) => event.preventDefault()}>
      <div className="settings__save-status">
        <p className="settings__hint">
          바꾼 값은 바로 저장됩니다. 받아쓸 소리와 모델 설정은 번역을 껐다 켠
          뒤부터 적용됩니다.
        </p>
        {saveResult.kind === "saved" && (
          <span role="status">저장했습니다.</span>
        )}
        {saveResult.kind === "failed" && (
          <span role="alert">저장하지 못했습니다: {saveResult.message}</span>
        )}
      </div>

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

      <WhisperModelField
        selected={draft.whisperModel}
        onSelect={(whisperModel) => edit({ whisperModel })}
        downloadUrl={draft.whisperDownloadUrl}
        onDownloadUrlChange={(whisperDownloadUrl) =>
          edit({ whisperDownloadUrl })
        }
        files={whisperModelFiles}
      />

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
        Claude API 주소
        <input
          type="text"
          autoComplete="off"
          spellCheck={false}
          placeholder="비워 두면 https://api.anthropic.com 에 직접 연결합니다"
          value={draft.claudeBaseUrl}
          onChange={(event) => edit({ claudeBaseUrl: event.target.value })}
        />
      </label>
      <p className="settings__hint">
        사내 게이트웨이를 거쳐 Claude를 쓸 때만 입력합니다. 게이트웨이가 알려 준
        주소를 경로까지 그대로 넣으세요(예:
        https://gateway.example.com/claude/v2). 요청은 그 뒤에 /v1/messages를
        붙여 보내며, API 키도 게이트웨이가 발급한 것을 씁니다.
      </p>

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
    </form>
  );
}
