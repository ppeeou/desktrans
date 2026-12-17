// Claude API 키 입력.
//
// 키는 비밀번호와 같아서 다른 설정과 달리 설정 파일이 아닌 운영체제의 보안 저장소에
// 따로 저장한다. 그래서 이 입력은 자기만의 저장 버튼을 갖고, 저장해 둔 키를 다시
// 화면에 보여주지도 않는다.

import { useState, type FormEvent } from "react";

type SaveResult =
  { kind: "none" } | { kind: "saved" } | { kind: "failed"; message: string };

interface ClaudeApiKeyFieldProps {
  /** 이미 저장된 키가 있는지. */
  hasKey: boolean;
  /** 키를 저장한다. 빈 문자열이면 지운다. 실패하면 보여줄 메시지로 reject한다. */
  onSave: (key: string) => Promise<void>;
}

export function ClaudeApiKeyField({ hasKey, onSave }: ClaudeApiKeyFieldProps) {
  const [key, setKey] = useState("");
  const [saveResult, setSaveResult] = useState<SaveResult>({ kind: "none" });

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await onSave(key);
      setKey("");
      setSaveResult({ kind: "saved" });
    } catch (error) {
      setSaveResult({ kind: "failed", message: String(error) });
    }
  };

  return (
    <form onSubmit={(event) => void submit(event)}>
      <fieldset>
        <legend>Claude API 키</legend>
        <p className="settings__hint">
          {hasKey
            ? "키가 저장되어 있습니다. 바꾸려면 새 키를 입력하고, 지우려면 비운 채 저장하세요."
            : "Claude를 쓰려면 필요합니다. 이 PC의 보안 저장소에만 보관됩니다."}
        </p>
        <div className="settings__inline">
          <input
            type="password"
            aria-label="Claude API 키"
            autoComplete="off"
            placeholder={hasKey ? "저장됨" : "sk-ant-..."}
            value={key}
            onChange={(event) => {
              setKey(event.target.value);
              setSaveResult({ kind: "none" });
            }}
          />
          <button type="submit">키 저장</button>
        </div>
        {saveResult.kind === "saved" && (
          <span role="status">저장했습니다.</span>
        )}
        {saveResult.kind === "failed" && (
          <span role="alert">{saveResult.message}</span>
        )}
      </fieldset>
    </form>
  );
}
