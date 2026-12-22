# 2026-12-18 第一輪驗證紀錄

環境為 macOS arm64、rustc 1.99.1、Node 24.22.1、@yao-pkg/pkg 6.24.0。重現命令見 [README](../README.md)。

| 項目 | 實際結果 | 尚待驗收 |
|---|---|---|
| 01 | Rust 3 項測試通過，涵蓋分支、合併、缺父、循環及交換兩端的對稱性 | WASM 編譯 E0463，缺少目標標準庫。未比對 WASM 結果 |
| 02 | 模擬授權網址、US/EU 回呼、取消、錯誤 state 及主機拒絕 | 真實授權、取消、重授權、回呼註冊及安全審查 |
| 03 | 02 與 03 合計 5 項 Node 測試通過，含模擬事件、下載比對、寫入限制與錯誤遮蔽 | 無實際來源的 CORS 或 pCloud 傳輸結果 |
| 06 | 獨立 Node 程式及 pkg 成品各以 N-API 和子程序比對 10 組預期值，封裝後重新啟動兩次皆通過 | 真正 runner、有無 Bot、程序中斷復原、多入口互斥、Windows、簽章與安裝 |

## 解讀限制

01 的 [輸入](../poc/01-native-wasm/cases.json) 每列依序為父集合編碼、本端集合、遠端集合、預期結果。每個版本佔四個位元表示父集合，單筆最多四版，兩端各自須包含全部祖先。輸出依序以低位表示分支尖端、上傳集合、下載集合及多分支旗標。0xffffffff 表示無效。僅驗證跨語言邊界，尚未處理內容相同、刪除、持久化或真實併發。

06 使用 C 薄封裝呼叫 Rust 靜態庫。pkg 對動態 require 發出警告。測試將 azsync.node、azsync-core 和 cases.json 外置於成品旁，未驗證單檔分發。兩條路徑均可保留，尚無證據選定最終執行者。

02、03 的環境無法解析 api.pcloud.com、eapi.pcloud.com、static.rust-lang.org，且本機監聽 127.0.0.1 回報 EPERM。未取得測試 Client ID。這些結果無法判斷服務端是否接受請求。[授權文件](https://docs.pcloud.com/methods/oauth_2.0/authorize.html) 列出 Token Flow。[getfilelink](https://docs.pcloud.com/methods/streaming/getfilelink.html) 明列 Web 限制。請區分 API 拒絕、網路錯誤與瀏覽器封鎖，並分別記錄區域、瀏覽器、來源及各步結果，不保存秘密。
