// 음성 인식 모델을 고르고, 모델 파일을 관리하는 입력.
//
// 모델마다 받아 두었는지, 얼마나 큰지, 지금 쓰이는지를 보여주고, 미리 받기·지우기·
// 파일에서 가져오기를 할 수 있게 한다. 받은 값을 그리기만 하고, 실제로 파일을 다루는 일은
// 밖(`useWhisperModels`)에서 받는다.

import { useState } from "react";
import type { WhisperModelLibrary } from "../lib/ipc";
import { WHISPER_MODELS, type WhisperModel } from "../lib/settings";

const DESCRIPTIONS: Record<WhisperModel, string> = {
  base: "가장 빠름, 정확도 낮음",
  small: "균형",
  "large-v3-turbo": "가장 정확함, 느린 PC에는 무거움",
};

/** 내려받는 동안의 진행 상황. */
export interface DownloadProgress {
  downloadedBytes: number;
  /** 전체 크기. 아직 모르면 `null`. */
  totalBytes: number | null;
}

/** 모델 파일들의 상태와, 그것을 바꾸는 동작. `useWhisperModels`가 만들어 준다. */
export interface WhisperModelFiles {
  /** 아직 불러오는 중이면 `null`. */
  library: WhisperModelLibrary | null;
  /** 내려받고 있는 모델의 진행 상황. */
  downloads: Partial<Record<WhisperModel, DownloadProgress>>;
  /** 파일에서 가져오고 있는 모델. */
  importing: WhisperModel | null;
  /** 마지막 동작이 실패했을 때 보여줄 메시지. */
  error: string | null;
  download: (model: WhisperModel) => void;
  remove: (model: WhisperModel) => void;
  importFile: (model: WhisperModel) => void;
  openFolder: () => void;
}

interface WhisperModelFieldProps {
  selected: WhisperModel;
  onSelect: (model: WhisperModel) => void;
  /** 모델을 내려받을 곳. 비어 있으면 기본 배포처. */
  downloadUrl: string;
  onDownloadUrlChange: (url: string) => void;
  files: WhisperModelFiles;
}

export function WhisperModelField({
  selected,
  onSelect,
  downloadUrl,
  onDownloadUrlChange,
  files,
}: WhisperModelFieldProps) {
  const { library, downloads, importing } = files;
  const inUse = library?.inUse ?? null;
  // 파일을 바꾸는 일은 한 번에 하나만 할 수 있다.
  const isBusy = Object.keys(downloads).length > 0 || importing !== null;
  const selectedFile = library?.models.find((file) => file.model === selected);

  return (
    <fieldset>
      <legend>음성 인식 모델</legend>
      <p className="settings__hint">
        클수록 정확하지만 느립니다. 자막이 말보다 계속 늦으면 더 가벼운 모델을
        고르세요.
      </p>

      {WHISPER_MODELS.map((model) => {
        const file = library?.models.find((each) => each.model === model);
        return (
          <ModelRow
            key={model}
            model={model}
            isSelected={model === selected}
            isInUse={model === inUse}
            downloadBytes={file?.downloadBytes ?? null}
            installedBytes={file?.installedBytes ?? null}
            download={downloads[model] ?? null}
            isImporting={model === importing}
            isBusy={isBusy || library === null}
            onSelect={() => onSelect(model)}
            onDownload={() => files.download(model)}
            onDelete={() => files.remove(model)}
            onImport={() => files.importFile(model)}
          />
        );
      })}

      {inUse !== null && inUse !== selected && (
        <p className="settings__hint">
          지금 번역은 {inUse} 모델로 돌고 있습니다. 고른 모델은 번역을 껐다 켠
          뒤부터 쓰입니다.
        </p>
      )}
      {selectedFile && selectedFile.installedBytes === null && (
        <p className="settings__hint">
          고른 모델은 아직 받지 않았습니다. 번역을 시작할 때{" "}
          {megabytes(selectedFile.downloadBytes)}를 내려받으며, 미리 받아 둘
          수도 있습니다.
        </p>
      )}
      {files.error !== null && <span role="alert">{files.error}</span>}

      <label className="settings__field">
        모델을 내려받는 주소
        <input
          type="text"
          placeholder="비워 두면 Hugging Face에서 받습니다"
          value={downloadUrl}
          onChange={(event) => onDownloadUrlChange(event.target.value)}
        />
      </label>
      <p className="settings__hint">
        Hugging Face에 접속할 수 없는 곳에서는 같은 이름의 파일을 둔 다른 주소를
        넣거나, 따로 받은 파일을 “파일에서 가져오기”로 넣으세요.
      </p>
      <div className="settings__actions">
        <button type="button" onClick={files.openFolder}>
          모델 폴더 열기
        </button>
      </div>
    </fieldset>
  );
}

interface ModelRowProps {
  model: WhisperModel;
  isSelected: boolean;
  isInUse: boolean;
  /** 내려받을 크기. 아직 모르면 `null`. */
  downloadBytes: number | null;
  /** 이 PC에 있는 파일의 크기. 없으면 `null`. */
  installedBytes: number | null;
  download: DownloadProgress | null;
  isImporting: boolean;
  /** 다른 파일 작업이 진행 중이라 지금은 파일을 바꿀 수 없는지. */
  isBusy: boolean;
  onSelect: () => void;
  onDownload: () => void;
  onDelete: () => void;
  onImport: () => void;
}

function ModelRow({
  model,
  isSelected,
  isInUse,
  downloadBytes,
  installedBytes,
  download,
  isImporting,
  isBusy,
  onSelect,
  onDownload,
  onDelete,
  onImport,
}: ModelRowProps) {
  // 지우기는 되돌리려면 다시 받아야 하므로 한 번 더 묻는다.
  const [isConfirmingDelete, setIsConfirmingDelete] = useState(false);
  const isInstalled = installedBytes !== null;
  const isChanging = download !== null || isImporting;

  return (
    <div className="settings__model">
      <label>
        <input
          type="radio"
          name="whisper-model"
          checked={isSelected}
          onChange={onSelect}
        />
        {model} — {DESCRIPTIONS[model]}
        {isInUse && <span className="settings__badge">사용 중</span>}
      </label>
      <div className="settings__model-file">
        <span>
          {statusText({ downloadBytes, installedBytes, download, isImporting })}
        </span>
        {!isInstalled && !isChanging && (
          <>
            <button
              type="button"
              aria-label={`${model} 내려받기`}
              disabled={isBusy}
              onClick={onDownload}
            >
              내려받기
            </button>
            <button
              type="button"
              aria-label={`${model} 파일에서 가져오기`}
              disabled={isBusy}
              onClick={onImport}
            >
              파일에서 가져오기
            </button>
          </>
        )}
        {isInstalled && !isConfirmingDelete && (
          <button
            type="button"
            aria-label={`${model} 삭제`}
            disabled={isBusy || isInUse}
            title={isInUse ? "번역을 끈 뒤에 지울 수 있습니다" : undefined}
            onClick={() => setIsConfirmingDelete(true)}
          >
            삭제
          </button>
        )}
        {isInstalled && isConfirmingDelete && (
          <>
            <button
              type="button"
              aria-label={`${model} 정말 삭제`}
              onClick={() => {
                setIsConfirmingDelete(false);
                onDelete();
              }}
            >
              정말 삭제
            </button>
            <button type="button" onClick={() => setIsConfirmingDelete(false)}>
              취소
            </button>
          </>
        )}
      </div>
    </div>
  );
}

function statusText(file: {
  downloadBytes: number | null;
  installedBytes: number | null;
  download: DownloadProgress | null;
  isImporting: boolean;
}): string {
  if (file.download !== null) return downloadText(file.download);
  if (file.isImporting) return "파일에서 가져오는 중…";
  if (file.installedBytes !== null) {
    return `받아 둠 · ${megabytes(file.installedBytes)}`;
  }
  if (file.downloadBytes !== null) {
    return `아직 받지 않음 · ${megabytes(file.downloadBytes)}`;
  }
  return "확인 중…";
}

function downloadText(download: DownloadProgress): string {
  const { downloadedBytes, totalBytes } = download;
  if (totalBytes === null || totalBytes === 0) {
    return `내려받는 중 (${megabytes(downloadedBytes)})`;
  }
  const percent = Math.floor((downloadedBytes / totalBytes) * 100);
  return `내려받는 중 ${percent}% (${megabytes(downloadedBytes)} / ${megabytes(totalBytes)})`;
}

/** 바이트 수를 "574MB"처럼 적는다. 파일 탐색기가 보여주는 크기와 같은 단위다. */
function megabytes(bytes: number): string {
  return `${Math.round(bytes / 1_000_000)}MB`;
}
