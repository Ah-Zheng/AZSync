# WebDAV 優先 · Phase 0

依 ADR-009，A3 優先接入 pCloud WebDAV，A5.1 再評估原生 API。驗證目標是共用加密物件、版本關係及復原規則。不同 Provider 各自保留認證及進度，切換時驗證 Vault 身分並完整比對。若條件寫入、憑證保管或清單成本無法滿足要求，保留退回原生 API 的路徑。

## 2026-12-18 驗證

Mac arm64、Rust 1.99.1。執行 `cargo test --locked --offline -p azsync-webdav`。7 項測試通過。測試在 reqwest 建立請求後注入模擬回應，沒有真實 TLS、HTTP 伺服器或帳號。完整回歸見本機 target/webdav-check.log。

| PoC | 已驗證 | 待補證據 |
|---|---|---|
| 14 | US/EU 端點、敏感授權標頭、401、路徑限制 | 真實 DNS、TLS、登入與 2FA |
| 15 | OPTIONS、MKCOL、PROPFIND Depth 1、GET、PUT，部分失敗或無效清單停止 | pCloud 實際 XML 與狀態碼 |
| 16 | 三個並行寫入者發布兩份不同內容；回應遺失時重試，412 讀回校驗，204 或內容不符停止 | 真實伺服器是否尊重 If-None-Match，兩機競爭與部分傳輸 |
| 17 | 10,000 筆模擬 XML 共 2,430,244 bytes，僅一個強 ETag 改變時選出一筆，弱或缺失時重驗 | 真實列舉成本、目錄分片、持久化索引 |
| 18 | 隨機 AES-GCM 密文經 Provider 讀回解密 | 真實跨機復原、索引加密與憑證儲存 |
| 19 | 共用記憶體物件庫模擬第二種讀取方式，驗證既有物件名稱與內容不必重寫 | 原生 API 真實路徑對應、可見性與加密 Vault 身分驗證 |

Provider 接收呼叫者已封裝的位元組，使用密文 SHA-256 作為名稱。重試須沿用完全相同的密文。清單僅接受專用目錄及小寫十六進位物件名稱，缺少項目不能推導刪除。單次回應及上傳各限 32 MiB，使用阻塞式 HTTP。未接入正式同步引擎，暫不提供 MOVE、DELETE 或自動清理。條件請求遭忽略時，事後拒絕 204 無法逆轉已發生的覆寫。

## 實機探測

從專案根目錄以私人終端機執行。依[官方區域設定](https://help.pcloud.com/article/connect-to-pcloud-using-webdav-and-rsync)選 us 或 eu。只使用隔離測試帳號。帳密透過互動輸入與標準輸入管道傳送，不寫入設定檔。工具未實作安全記憶體抹除或 Keychain，請勿傳送密碼給他人。

```sh
python3 poc/webdav.py us
```

預設只查 /AZSync-PoC/。404 可能表示目錄尚未建立。確認要建立目錄及留下一份隨機檔案時才使用以下選項。

```sh
python3 poc/webdav.py us --write-fixture
```

寫入模式會上傳一份 128 bytes 隨機內容，讀回及列舉，不再主動重送第二次 PUT。未知的既有檔名會中止掃描。測試目錄只限制程式操作範圍，並未縮小帳號憑證本身的權限。正式資料不得用於此測試。

## MKCOL 實機追蹤

實機回報 OPTIONS 200、目錄 PROPFIND 404、MKCOL 等待 30005 ms 逾時，新連線複查仍為 404。尚無法確認原因。新版在查詢測試目錄前會先向根目錄送出 Depth 0 PROPFIND，僅檢查根資源本身，不列子項。根資源未通過時停止。寫入模式僅在測試目錄為 404 時嘗試一次不帶尾斜線的 MKCOL，逾時後只複查一次。11 項本機測試通過，仍需實機比對。

第二輪實機回報根目錄 Depth 0 回傳 207，測試目錄 404，無尾斜線的 MKCOL 仍逾時 30005 ms，複查 404。尚未發送 PUT。可在 pCloud 網頁根目錄建立空白 AZSync-PoC，再執行 `python3 poc/webdav.py us --existing-only`（歐洲用 eu）。此模式絕不建立目錄，會寫入並保留隨機測試檔，首次上傳結果不明時以 GET 複查。讀回正確後再測相同內容的條件寫入。

## 空目錄確認後的 PUT 診斷

實機已列出空的 /AZSync-PoC/，第一次 PUT 於 30005 ms 逾時，緊接的 GET 回傳 404。當下無法確認寫入，尚未測到重複條件寫入。舊版隨機識別碼沒有保存，日後出現的 128 bytes 物件即使摘要吻合也無法確定來自該輪。

在獨立測試目錄使用 `python3 poc/webdav.py us --check-upload`。目錄非空時不寫入，單一既有物件可驗證摘要。目錄為空且固定測試物件 GET 回傳 404 時，才以 If-None-Match: * 嘗試一次 PUT，留下一份固定 128 bytes 的公開測試內容。診斷模式 PUT 等待上限 90 秒。若上傳結果不明且立即 GET 為 404，再間隔 2、5、10 秒唯讀複查。17 項本機測試通過，實機結果待補。

## 條件式 PUT 對照

實機回報目錄空白，預查 404，條件 PUT 90003 ms 逾時。其後立即 GET 及三次延遲 GET 都是 404。寫入尚未驗收。本機 Remotely Save 一般完整檔案上傳路徑使用 overwrite=true，未加 If-None-Match。這無法單獨解釋 MKCOL 也逾時。

`python3 poc/webdav.py us --plain-fixture` 是一次性對照。限隔離空目錄，隨機 128 bytes 的 SHA-256 名稱預查 404 後，送一次無條件 PUT 並 GET 驗證。檔案會保留。不得用於正式資料，預查無法保證原子性。一般上傳仍保留條件標頭。若對照成功，仍需複驗服務端條件支援；若同樣逾時，優先核對其他用戶端從同一網路寫入是否成功。19 項本機測試通過。

## 獨立 HTTP 用戶端對照

實機 HTTP/1.1 普通 PUT 同樣於 90002 ms 逾時，GET 404。集合 Allow 的首個欄位未列 PUT 或 MKCOL，無法判斷新子項目的權限。Rust 診斷改讀所有 Allow 欄位。[RFC 9110 §10.2.1](https://www.rfc-editor.org/rfc/rfc9110.html#section-10.2.1) 說明 Allow 僅描述請求目標。

執行 python3 poc/webdav_control.py us --write，以 Python urllib 對照。省略 --write 則唯讀。檢查專用空集合與 DAV 權限，未提供權限屬性時顯示 unknown。明確未列 bind/write/all 時保守停止。寫入模式以 GET 預查隨機子路徑，在 404 後最多一次無條件 PUT，保留 128 bytes，網路逾時後只查 GET。每次 socket 等待上限 20 秒。與 Rust 的 HTTP 實作、代理設定與時間限制可能不同，結果僅供定位。未連線實測。

首次 Python 實測集合 OPTIONS 200、PROPFIND 207，權限屬性未知，子路徑 OPTIONS 逾時，未執行 PUT。移除非必要 OPTIONS。新版順序為 PROPFIND、GET 預查、單次 PUT、GET 驗證。預查未取得 404 時禁止寫入。

Python 第一次實際 PUT 逾時，GET 404。使用者回報 Obsidian 可上傳。本機 Remotely Save 預設 Cache-Control: no-cache，使用 Obsidian requestUrl 的分支會移除明確設定的 Content-Length，由宿主處理。

python3 poc/webdav_control.py us --compare 使用 no-cache，比較原有雜湊檔名和較短的 .md 檔名。同一組隨機 128 bytes，最多兩次 PUT。只有 A 寫入後讀回 404，重新驗證空目錄與新檔名後才嘗試 B。只報告是否設定代理，無法據此判定實際路由。測試檔會保留，若 B 成功，後續使用 Rust 嚴格列舉前需先移走測試用 .md。單次結果不能證明快取或副檔名是唯一原因。

首次 --compare 回報 HTTPS proxy configured: False，目錄 PROPFIND 在取得 HTTP 狀態前發生 URLError，沒有上傳。無法由此推斷快取標頭或寫入權限。新版 --diagnose 唯讀比較預設和 no-cache 兩種 PROPFIND，--compare 先執行相同比較，兩次均確認空目錄才進入上傳測試。錯誤只顯示類型及錯誤碼，不顯示原始例外文字。

## 2026-12-19 延遲可見性查證

使用者回報隔數小時後首次列舉已見 5 個合法格式的物件名，隨後新 PUT 90003 ms 逾時、立即 GET 404。前 5 個名稱不能歸屬本輪寫入。暫停重跑上傳。python3 poc/webdav.py us --audit 只列舉測試目錄並 GET 最多 32 筆，以檔名核對內容 SHA-256、128 bytes 長度與固定向量。known_fixture 為 true 時表示找到 --check-upload 固定內容，其餘隨機內容無法直接歸屬個別歷史請求。unavailable 包含中斷後未讀取的項目。非空目錄下 --existing-only 和 --write-fixture 也不再新增測試物件。21 項 Rust Provider 測試通過。

## 2026-12-19 實機稽核與待驗證紀錄

使用者提供的 --audit 結果為 listed=5、verified_128=5、known_fixture=true，其餘計數為 0。五筆皆可讀取，長度及 SHA-256 符合，固定測試向量確定已存在。其他四筆與先前測試相符但不能追溯至特定請求。五筆在最新 PUT 前已列出，故不能證明最新 PUT 成功。無法由此判定寫入完成時間、可見性延遲來源、跨裝置收斂或條件式寫入支援。

Rust 診斷 CLI 會在 PUT 前於 .poc-receipts/ 依端點與帳號摘要保存物件 ID 空檔，不存密碼和內容。PendingVerification 表示結果未知，退出碼 2。python3 poc/webdav.py us --verify-pending 僅按記錄 GET，驗證成功才移除本機待驗證記錄；不會回補舊版測試的 ID。遇到長期缺件須另行決定何時重試，不會自動發布。程序在建立紀錄後、發送前中斷也可能留下未送出的待驗證項。正式引擎仍需交易式 outbox 保管原密文。22 項 Rust WebDAV 測試通過。
