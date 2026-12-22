# A3／A4 與 AZMinecraft 隔離整合驗證

2026-12-19。執行地點為 AZSync Repository，使用相鄰 AZMinecraft 已建置的 core、runner、server-mcfallout 和 YAML 套件。所有測試資料均由測試程式在臨時目錄產生。無需登入 Minecraft、啟動 Bot、提供真實憑證或修改正式檔案。

## 重現

在 macOS arm64、Node 24 與 Rust 1.99.1 測試。需本機 Cargo 快取及 AZMinecraft 的既有建置產物。

```sh
cargo build --locked --offline -p azsync-engine
node --test adapters/azminecraft/*.test.mjs
cargo test --locked --offline --all-features -p azsync-webdav
```

完整回歸命令為 `sh poc/check.sh`。這些命令都不寫入遠端帳號。

## 四個端到端案例

| 案例 | 驗證 |
|---|---|
| 兩台離線編輯 | 移走共享目錄後分別新增熔爐及刷怪塔，恢復後三端保有三筆地點。主倉庫座標分歧時保留兩個版本，第三台 YAML 不變 |
| 拒絕危險寫回 | 缺檔、壞 YAML、套用前外部修改均停止。不得以過期基準覆蓋後來的改動 |
| 工作流程與藍圖 | 使用現有解析器、合成的單方塊 .litematic，驗證缺引用、壞檔、路徑越界、過期預覽、未捕捉本地變更與還原成新版本 |
| 換機 | 全新目錄以復原金鑰讀回主裝置的三個加密物件，依地點、藍圖、流程順序驗證套用。逐位元比對藍圖與流程，重跑物件集合不變，.env 未傳輸 |

## WebDAV 邊界

Rust 引擎的 webdav feature 只接受 EngineCollection，固定使用 /AZSync-Encrypted-v1/。舊 /AZSync-PoC/ 及其五筆測試檔不參與。模擬驗證條件 PUT、GET、PROPFIND 的 URL 和回傳路徑隔離。實機上傳逾時與延遲可見性的問題仍待驗證。

Python CLI 僅在 sync 明確指定 --webdav us 或 --webdav eu 時啟用，需預建專用空目錄、獨立測試帳號與本機實驗 Vault。CLI 會傳輸已排入佇列的密文。WebDAV 只交換版本物件，Vault 標頭仍由本機 --vault 提供，未做雲端首次引導。請勿將已使用 LocalFolder 的裝置進度直接改指另一個全空遠端。此功能未在使用者帳號實測。Node 轉接器目前用 LocalFolder 作端到端驗證。

## 正式接入前仍需處理

- 這是隔離的轉接器，沒有註冊到桌面、網頁或 runner。未實測 Windows、真實 Bot 多開、排程與執行中的任務。
- 地點暫用 Profile 與忽略大小寫名稱的摘要配對，明確改名或缺少原有地點會停止。保留既有未知欄位，不保證將未知欄位複製到新機。正式穩定 ID 與舊版寫回相容性尚待決定。
- 地點寫回使用 SQLite 意圖紀錄、指紋比對、同目錄替換。未接入相同鎖的外部寫入仍有競爭窗口。工作流程與藍圖以單檔為單位，未提供整個 Profile 的交易式快照。工作流程只解析常見靜態引用，不解析完整命令語意，絕不自動執行。
- 此版使用同一測試資料集的紀錄前綴，暫不提供三類資料獨立授權。Node 透過同步子程序呼叫 Rust，歷史傳輸為完整 JSON，藍圖用 Base64 封裝，未做 16 MiB 多版本壓力驗證。不可直接當作正式 Bot 的事件處理路徑。
