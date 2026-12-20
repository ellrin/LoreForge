# API / Schema 契約變更請求（CONTRACT_REQUEST）

前端（Astra 6.3）如需新增端點、欄位或 SSE 事件型別，請依下列格式追加於最下方，由後端同步更新 `contracts/types.ts`、`contracts/openapi.yaml` 與 `crates/crs-core/src/schema/`，切勿私自修改契約欄位名稱。

## 請求範本
- **日期 / 模組**：YYYY-MM-DD / M0x
- **目標端點或型別**：例如 `GET /api/world` / `DistrictSummary`
- **新增欄位與型別**：例如 `accentColor?: string`
- **用途說明**：一句話說明原因
- **狀態**：`open` | `done`
