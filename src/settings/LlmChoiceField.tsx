// 번역이나 요약에 쓸 서비스와 모델을 고르는 입력.
//
// 모델 목록은 서비스마다 다르고(Ollama는 PC에 설치된 것만) 가져오는 데 시간이 걸리므로
// 이 컴포넌트가 직접 불러와 들고 있는다. 불러오는 방법은 밖에서 받는다.

import { useEffect, useMemo, useState } from "react";
import type { LlmChoice, LlmProvider } from "../lib/settings";

const PROVIDER_LABELS: Record<LlmProvider, string> = {
  claude: "Claude (인터넷, API 키 필요)",
  ollama: "Ollama (이 PC에서 실행)",
};

interface LlmChoiceFieldProps {
  /** 무엇에 쓸 모델인지. 예: "번역". 입력의 이름표에 쓴다. */
  purpose: string;
  hint: string;
  choice: LlmChoice;
  /** Ollama의 모델 목록을 물어볼 주소. */
  ollamaUrl: string;
  /** 고를 수 있는 모델 이름들을 가져온다. 실패하면 보여줄 메시지로 reject한다. */
  loadModels: (provider: LlmProvider, ollamaUrl: string) => Promise<string[]>;
  onChange: (choice: LlmChoice) => void;
}

export function LlmChoiceField({
  purpose,
  hint,
  choice,
  ollamaUrl,
  loadModels,
  onChange,
}: LlmChoiceFieldProps) {
  // 목록이 어느 서비스의 것인지 함께 기억한다. 서비스를 바꾼 직후, 새 목록이 오기 전에
  // 이전 서비스의 목록을 잘못 쓰지 않기 위해서다.
  const [loaded, setLoaded] = useState<{
    provider: LlmProvider;
    models: string[];
    error: string | null;
  } | null>(null);
  // 새로고침 버튼을 누를 때마다 올려서 목록을 다시 불러오게 한다.
  const [reloadCount, setReloadCount] = useState(0);

  useEffect(() => {
    let isCurrent = true;
    const provider = choice.provider;
    loadModels(provider, ollamaUrl)
      .then((models) => {
        if (isCurrent) setLoaded({ provider, models, error: null });
      })
      .catch((error: unknown) => {
        if (isCurrent)
          setLoaded({ provider, models: [], error: String(error) });
      });
    return () => {
      isCurrent = false;
    };
    // 주소는 글자를 칠 때마다 바뀌므로 감시하지 않는다. 다 고친 뒤 새로고침을 누르면 된다.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [choice.provider, reloadCount, loadModels]);

  const isLoadedForThisProvider = loaded?.provider === choice.provider;
  const models = useMemo(
    () => (isLoadedForThisProvider ? loaded.models : []),
    [isLoadedForThisProvider, loaded],
  );
  const loadError = isLoadedForThisProvider ? loaded.error : null;

  // 서비스를 바꾼 직후에는 고른 모델이 없다. 목록이 오면 첫 번째를 골라 둔다.
  useEffect(() => {
    if (choice.model === "" && models.length > 0) {
      onChange({ ...choice, model: models[0] });
    }
  }, [choice, models, onChange]);

  // 저장해 둔 모델이 목록에 없어도(Ollama에서 지웠거나 목록을 못 불러왔을 때) 선택은 유지한다.
  const options =
    choice.model === "" || models.includes(choice.model)
      ? models
      : [choice.model, ...models];

  return (
    <fieldset>
      <legend>{purpose} 모델</legend>
      <p className="settings__hint">{hint}</p>
      <label className="settings__field">
        {purpose} 서비스
        <select
          value={choice.provider}
          onChange={(event) =>
            onChange({
              provider: event.target.value as LlmProvider,
              model: "",
            })
          }
        >
          {Object.entries(PROVIDER_LABELS).map(([provider, label]) => (
            <option key={provider} value={provider}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <label className="settings__field">
        {purpose} 모델
        <div className="settings__inline">
          <select
            value={choice.model}
            onChange={(event) =>
              onChange({ ...choice, model: event.target.value })
            }
          >
            {options.map((model) => (
              <option key={model} value={model}>
                {model}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={() => setReloadCount((count) => count + 1)}
          >
            목록 새로고침
          </button>
        </div>
      </label>
      {loadError !== null && <span role="alert">{loadError}</span>}
    </fieldset>
  );
}
