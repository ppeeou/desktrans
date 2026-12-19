import { useEffect, useState } from "react";
import {
  deleteWhisperModel,
  downloadWhisperModel,
  importWhisperModel,
  listWhisperModels,
  onWhisperModelDownload,
  onWhisperModelsChanged,
  openWhisperModelFolder,
  pickWhisperModelFile,
  type WhisperModelLibrary,
} from "../lib/ipc";
import type { WhisperModel } from "../lib/settings";
import type { DownloadProgress, WhisperModelFiles } from "./WhisperModelField";

type Downloads = Partial<Record<WhisperModel, DownloadProgress>>;

/**
 * 음성 인식 모델 파일들의 상태와, 받기·지우기·가져오기 동작을 돌려준다.
 *
 * 상태는 Rust 쪽이 알고 있다. 여기서는 달라졌다는 알림이 올 때마다 다시 물어본다.
 * 번역을 켜면서 시작된 내려받기도 같은 알림으로 오므로 이 화면에 함께 보인다.
 */
export function useWhisperModels(): WhisperModelFiles {
  const [library, setLibrary] = useState<WhisperModelLibrary | null>(null);
  const [downloads, setDownloads] = useState<Downloads>({});
  const [importing, setImporting] = useState<WhisperModel | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let isMounted = true;
    const reload = async () => {
      const latest = await listWhisperModels();
      if (!isMounted) return;
      setLibrary(latest);
      // 끝났거나 실패한 내려받기의 진행 표시는 거둔다.
      setDownloads((current) => onlyOf(current, latest.downloading));
    };

    void reload();
    const subscriptions = [
      onWhisperModelsChanged(() => void reload()),
      onWhisperModelDownload(({ model, downloadedBytes, totalBytes }) => {
        if (!isMounted) return;
        setDownloads((current) => ({
          ...current,
          [model]: { downloadedBytes, totalBytes },
        }));
      }),
    ];

    return () => {
      isMounted = false;
      for (const subscription of subscriptions) {
        void subscription.then((unsubscribe) => unsubscribe());
      }
    };
  }, []);

  /** 동작을 실행하고, 실패하면 그 이유를 화면에 남긴다. */
  const run = (action: Promise<void>) => {
    setError(null);
    action.catch((reason: unknown) => setError(String(reason)));
  };

  const importFile = async (model: WhisperModel) => {
    const path = await pickWhisperModelFile();
    if (path === null) return;
    setImporting(model);
    try {
      await importWhisperModel(model, path);
    } finally {
      setImporting(null);
    }
  };

  return {
    library,
    downloads,
    importing,
    error,
    download: (model) => {
      // 첫 진행 상황이 오기 전에도 받는 중임이 보이게 한다.
      setDownloads((current) => ({
        ...current,
        [model]: { downloadedBytes: 0, totalBytes: null },
      }));
      run(downloadWhisperModel(model));
    },
    remove: (model) => run(deleteWhisperModel(model)),
    importFile: (model) => run(importFile(model)),
    openFolder: () => run(openWhisperModelFolder()),
  };
}

/**
 * 지금 내려받고 있는 모델(`downloading`)의 진행 상황만 남긴다. 없으면 모두 비운다.
 * 창을 내려받는 도중에 열었다면 진행 상황을 아직 모른다. 그때는 0에서 시작한다.
 */
function onlyOf(
  downloads: Downloads,
  downloading: WhisperModel | null,
): Downloads {
  if (downloading === null) return {};
  const progress = downloads[downloading] ?? {
    downloadedBytes: 0,
    totalBytes: null,
  };
  return { [downloading]: progress };
}
