import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

export interface AvailableUpdate {
  update: Update;
  version: string;
  currentVersion: string;
  date?: string;
  body?: string;
}

export async function checkForUpdate(): Promise<AvailableUpdate | null> {
  const update = await check();
  if (!update) return null;
  return {
    update,
    version: update.version,
    currentVersion: update.currentVersion,
    date: update.date ?? undefined,
    body: update.body ?? undefined,
  };
}

export async function installUpdate(
  info: AvailableUpdate,
  onProgress: (downloaded: number, total?: number) => void
): Promise<void> {
  let total: number | undefined;
  let downloaded = 0;
  await info.update.downloadAndInstall((event) => {
    if (event.event === "Started") {
      total = event.data.contentLength ?? undefined;
      onProgress(0, total);
    } else if (event.event === "Progress") {
      downloaded += event.data.chunkLength;
      onProgress(downloaded, total);
    } else if (event.event === "Finished") {
      onProgress(total ?? downloaded, total);
    }
  });
  await relaunch();
}
