# AZSync · Rust 原型

**接續開發請先讀 [開發交接紀錄](docs/HANDOFF.md)**（2026-12-19）。

執行 `python3 -B scripts/demo.py` 可在暫存目錄體驗三台裝置的離線編輯、解密復原、分支合併和還原。只使用測試資料。[A1／A2 使用說明及限制](docs/native-engine.md)

## AZMinecraft 整合實驗

[地點、工作流程、藍圖與 WebDAV 隔離驗證](docs/azminecraft-lab.md) · 建置引擎後可執行 `node --test adapters/azminecraft/*.test.mjs`。

## Phase 0

[POC-14～19 WebDAV 優先路線](docs/webdav.md) · [POC-01～13 狀態與限制](docs/phase-0-status.md) · 本機完整回歸命令為 `sh poc/check.sh`。

## Phase 0.1

獨立技術驗證。僅用虛構資料，尚未接入 AZMinecraft。詳見 [驗證紀錄](docs/phase-0.md)。

在 macOS arm64 使用 Node 24、Node headers、Clang 與 Rust 2024，於專案根目錄執行以下命令。

```sh
node --test poc/02-03-pcloud/probe.test.mjs
sh poc/06-runner/run.sh
sh poc/06-runner/run.sh --pkg
sh poc/06-runner/run.sh --wasm
```

封裝測試借用相鄰 AZMinecraft 的 pkg 工具及本機 Node 24.22.1 快取副本。產物放在 target。WASM 測試另需 rustup target add wasm32-unknown-unknown，透過 Node WebAssembly 執行。

瀏覽器實測請使用隔離的測試帳號及受控 HTTPS 靜態來源，僅提供 poc/02-03-pcloud 目錄。將開啟頁面的完整 URL（不含查詢與片段）登記為回呼。僅輸入公開 Client ID。頁面使用 Token Flow 驗證可行性，正式授權方案仍待評估。請勿分享完整網址、網路紀錄或憑證。

預設只讀取游標及指定目錄。明確勾選寫入且列舉為空時才嘗試上傳一份隨機測試檔，檔案留在測試目錄。空目錄檢查無法排除其他程序同時寫入。下載僅探測官方 getfilelink 路徑，另需驗證其他允許的下載方式。

## Phase 0.2 併發與中斷復原

使用 Node 24 執行 `node --test poc/04-11-recovery/recovery.test.mjs`。測試會在暫存目錄建立獨立資料庫，僅終止測試自行啟動的子程序。詳見 [POC-04 與 POC-11 紀錄](docs/recovery.md)。
