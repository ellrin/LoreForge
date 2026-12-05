# L-Council（私人 repo 的起始結構）

```
roles/<id>/role.toml          角色：name（最多 4 個字）、kind、traits（特點）、speaks_first、web、edits、
                              voice（系統聲音，空白＝預設）、voice_rate（預設 1.0）
roles/<id>/picture.<ext>      （選用）自訂的圖；沒有就用該角色種類的預設圖示
meetings/<id>/                會議（App 自己寫，開第一場會時才有）：meeting.toml、log.jsonl、minutes.json、
                              seats/<seat>/buffer.jsonl、queries.jsonl、parked.json、proposals.json
```

- 範本有五個中性角色：`scribe`（書記）、`search`（搜尋）、`expert`（專家）、`user`（使用者）、`echo`。
  只有 `search` 可以上網（`web`），只有 `echo` 可以改論文（`edits`，要作者同意）。沒有設定聲音和圖。
- 要改角色就改 `private/LoreCouncil/roles/` 裡的檔案（第一次啟動從這裡複製，之後不再覆蓋）。
- 金鑰不放這裡（在系統鑰匙圈）；本機模型在 `LOCAL_LLM_HOME`。
