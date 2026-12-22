# A1／A2 · Rust 本機原型

2026-12-19。此版本供虛構資料驗證，尚未提供正式資料遷移或金鑰保管。只在 macOS arm64 的本機檔案系統實測。未連接使用者的 pCloud、AZMinecraft 或 Obsidian。

## 一次執行完整示範

在 AZSync 根目錄執行 `python3 -B scripts/demo.py`。使用本機 Cargo 快取建置，建立臨時 Vault、復原檔和三個裝置目錄。每個操作啟動全新的 Rust 程序。示範會暫時移走自己的共享目錄、在 A 與 B 離線修改同一筆、重新連接，再由全新的 C 用復原檔解鎖。C 保留兩支、拒絕過期基準並解決衝突。A 刪除，B 從第一版還原，三端各自同步。離開時清除本次暫存目錄。

本機實測結果為 3 個獨立裝置目錄、6 個版本、0 衝突、0 待辦。示範中的 Mac、Windows 僅是虛構內容。跨作業系統仍待實測。

## 手動使用

以下路徑都在新建的沙盒。復原檔以明文金鑰的 Base64 形式保存，請勿上傳、貼入對話或放入同步資料夾。使用一次性的測試密碼。工具會將解密後的測試內容列在終端機。

```sh
lab="$(mktemp -d)"
python3 -B scripts/azsync.py init --vault "$lab/cloud" --local "$lab/A" --recovery "$lab/recovery"
python3 -B scripts/azsync.py put --vault "$lab/cloud" --local "$lab/A" --record home
python3 -B scripts/azsync.py sync --vault "$lab/cloud" --local "$lab/A" --record home
python3 -B scripts/azsync.py sync --vault "$lab/cloud" --local "$lab/B" --recovery "$lab/recovery" --record home
```

- init 要求三個全新路徑，父目錄已存在。共享 Vault 含 vault-v1 與 objects，local 放本機快取標頭、鎖及加密狀態。新裝置先 sync 一次，之後使用本地快取即可離線操作。
- status 加 --record 可查看 heads 與 history。新增以空基準開始。更新、delete、restore 都要對每個現有分支各提供一次 --expected 版本ID。restore 另需 --version 歷史ID，只接受同紀錄的非刪除版本。指定所有分支表示手動解決衝突。
- sync 交換整個資料集，--record 僅控制回傳的內容明細。verified 是累積已驗證的版本數。pending 是待驗證 ID，queued 是尚未發布的數量。兩者都清空後才算完成，conflicts 另外列出需要人工處置的紀錄數。
- retry --version 版本ID 僅重新排入待辦，不會立刻寫入。只有確認遺失且已評估延遲可見性後才手動操作。重試沿用原密文及 ID。例行 sync 只會 GET 已送出但未確認的項目。

## 實作與資料安全

- azsync-core 的 history 模組依父版本做拓撲排序，拒絕缺父、跨紀錄引用、重複父節點與循環。原本四版本位元遮罩僅供既有 FFI 相容測試。
- azsync-engine 每筆版本是完整文字紀錄或刪除標記，使用 AES-256-GCM 與新隨機 nonce。SHA-256 對封裝後位元組計算物件名稱。目錄清單缺件時直接讀回確認，仍缺件則停止，不推導刪除。未變動的已知版本不會每輪全量檢查內容。
- 每個裝置目錄只有一個持鎖程序。狀態及待辦一起加密後寫入暫存檔、同步、替換。先保存 Verifying 再發布，遇到未確認結果可重新啟動並只讀回比對。父版本尚未確認時，子版本不得發布。發布前程序退出也會留下待驗證狀態。
- 原型使用整份加密狀態檔。每次提交都會重寫全部歷史，大量版本的成本偏高。尚未採用正式 SQLite 儲存。需另驗斷電、磁碟滿載和 Windows 替換語意。
- LocalFolder 透過同目錄暫存檔及硬連結建立不可覆寫的物件。檔案系統不支援時會報錯。尚未驗證 pCloud Drive 或其他檔案同步工具是否保留此語意。需使用獨立、可信賴的測試目錄。
- Vault 原型使用 PBKDF2-HMAC-SHA256 600000 次、隨機鹽、主金鑰與獨立復原封裝。HKDF 依 Vault、App、Profile、Dataset 衍生資料金鑰。密碼重包僅測 Rust API，CLI 對快取標頭變更會拒絕同步。未實作正式更新協議、舊標頭回放保護、裝置撤銷、安全記憶體清除或平台鑰匙圈。
- webdav feature 可編譯 Rust Provider 介面。現有實機測試目錄含舊的未加密測試物件，禁止當成正式資料集。CLI 預設 LocalFolder。另提供 [A3 隔離測試目錄](azminecraft-lab.md)。WebDAV 真實 Vault 切換和延遲可見性尚未驗收。

## 回歸證據

執行 `cargo test --locked --offline --all-features -p azsync-engine` 或 `sh poc/check.sh`。後者另需原有 PoC 工具鏈，記錄見本機 target/a1-check.log。此次核心 4、引擎 7（含子程序入口）、WebDAV 22、Python 7、Node 30 均通過，另有 Rust 工作狀態測試。封裝後 10 組案例通過。Dart 與 WASM 因未安裝工具鏈跳過。子程序採 exit 中斷，不等同斷電。
