# AZSync 開發交接 · 2026-12-19

## 清除對話後從這裡開始

工作目錄為 `/Users/ahzheng/Documents/side-project/AZSync/`。請用繁體中文。使用者希望持續自主開發及驗證，只有影響產品、正式資料格式、授權、安全或其他重大決策才詢問。這次停下來是為了清除對話。接續時先確認 Git 和檔案現況，再開始下一個可獨立執行的工作，勿從頭重跑 WebDAV 人工診斷。

- 規劃在 `/Users/ahzheng/Documents/ObsidianVault/專案架構/AZSync/` 的 00～11。原始需求在 `ObsidianVault/技術筆記/pCloud 跨裝置資料同步規劃.md`。ADR-009 採 WebDAV 優先，pCloud Native API 留在 A5.1。Local Folder 已提前實作，供離線驗證。
- 首個整合專案在相鄰的 `../AZMinecraft/`。目前只借用已建置的解析器與工具，沒有改動正式程式、遊戲資料或 Bot。正式接入前讀其 AGENTS.md、決策及功能規格，尤其是多程序協調、一次性 --files 與桌面控制權限。正式地點 ID 遷移及設定 UI 尚未定案。
- 交接時 AZSync 已初始化 main，沒有任何 Git commit，現有原始碼和文件均在工作樹，尚未追蹤。請保留檔案，勿清理未追蹤內容。無憑證需要從對話還原。

## 已做到哪裡

Phase 0 有 19 項 PoC，仍有實機缺口。A1、A2 已有 Rust 原型，A3、A4 已做 Provider 與轉接器，A5 只驗證隔離情境，尚未正式上線。舊階段文件保留當時結果，以此交接及最新程式為準。

| 範圍 | 成果與入口 |
|---|---|
| A1 | crates/azsync-core/src/history.rs 做多筆版本圖與父版本排序。crates/azsync-engine/src/lib.rs 保存加密狀態、待辦及衝突。發送前保存 Verifying，未知結果只讀回，父版本未確認時子版本不發布。舊四版本位元模型只供 FFI 測試。 |
| A2 | [Rust 原型與操作](native-engine.md)。AES-256-GCM、密碼及復原金鑰封裝、資料範圍隔離。scripts/demo.py 已驗證斷開資料夾後離線修改、第三台復原、合併、刪除、還原，三端收斂至 6 版。正式金鑰儲存、撤銷、回放防護未完成。 |
| A3 | crates/azsync-engine/src/provider.rs 接 LocalFolder 和選配 webdav。LocalFolder 需支援硬連結，尚未實測 pCloud Drive。WebDAV 的 EngineCollection 使用預建 /AZSync-Encrypted-v1/，僅模擬驗證路徑隔離，Vault 標頭仍依賴本機。 |
| A4、A5 | [整合實驗](azminecraft-lab.md)。adapters/azminecraft/ 以相鄰專案的解析器驗證地點、工作流程、藍圖。換機、兩端新增地點、同筆衝突、拒絕過期寫回、單檔還原均通過。測試用暫存目錄和合成資料，沒有接入真實 runner。 |

## WebDAV 實機證據

詳見 [WebDAV 測試歷程](webdav.md)。使用者的 Obsidian Remotely Save 0.5.25 採美國區 webdav.pcloud.com，使用者確認可上傳。pCloud 開發者申請最後回報 Pending Review，尚未確認新狀態。

- MKCOL 逾時後使用者手動建立 /AZSync-PoC/。Rust、Python 的 PUT 曾逾時，即時 GET 404。數小時後使用者回報 5 筆，唯讀稽核全部 128 bytes 且 SHA-256 與檔名一致，其中一份符合已知固定內容。五筆在最新一次 PUT 前已可見，無法證明每次 PUT 成功、延遲長度或原因。不可把 404 當刪除，也不能把逾時當成寫入失敗後自動換 ID 重傳。
- 保留舊測試目錄與檔案。需要查證可用 `python3 poc/webdav.py us --audit` 唯讀。新版診斷收據在 .poc-receipts/，--verify-pending 只適用新版留下的 ID。勿索取或存入帳密。當前沙箱曾無法解析外網及開本機監聽埠，使用者 Mac 的實測與沙箱結果應區分。

## 建議接續順序

1. 先改進 A1 持久化。現行每次標記都重寫完整加密狀態，Rust SQLite 套件當時無離線快取，Node 的 SQLite 僅用在 PoC 和轉接器。先檢查依賴可用性，建立儲存介面及相容遷移測試。驗收舊資料可讀、版本 ID 不變、同一筆編輯和待辦一起提交、強制中斷可復原、資料不以明文落盤。若仍受依賴限制，先進行第 2 項。
2. 完成引擎級手動快照、還原前快照、回收桶、批次預檢與復原。缺件、過期確認或第三方改動不得造成部分覆寫。現有單筆還原和 JavaScript 記憶體模型無法代替這些驗收。
3. 加入同步排程、可取消工作、持久化延遲查證與狀態事件。補測 WebDAV 真實加密往返、條件寫入與部署平台。不要刪除或搬移既有五份測試資料。
4. A5 接入前處理穩定 ID、工作流程引用、所有寫入入口共用鎖、執行中 Bot 套用時機。現有地點名稱摘要僅用於實驗配對，AZMinecraft 解析器會忽略未知 id。還需 Windows、Dart/Flutter、WASM。設定頁和資料格式影響正式使用者時再確認。

## 重現與證據

macOS arm64、Rust 1.99.1、Node 24.22.1。預設 shell 可能為 Node 26。需相鄰 AZMinecraft 已安裝依賴和編譯產物。從專案根目錄執行：

```sh
export PATH="$HOME/.nvm/versions/node/v24.22.1/bin:$PATH"
sh poc/check.sh
python3 -B scripts/demo.py
```

最後完整回歸 target/a3-a4-check.log 結束碼 0。核心 4、引擎 7（含子程序入口）、WebDAV 23、Python 7、Node 34、額外工作狀態測試 1，共 76 個測試入口，重跑項目不重複計算。pkg 外置模組封裝有動態載入警告，10 組資料封裝後通過。Dart 和 WASM 跳過。target 未受版本控制。另見 [POC-01～13](phase-0-status.md)、[崩潰測試](recovery.md)。
