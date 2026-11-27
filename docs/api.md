# HTTP 接口

所有接口同源，不需要登录。JSON 请求带 `Content-Type: application/json`，出错时返回 `{"error":"说明"}`。

## 消息

| 方法与路径 | 作用 |
| --- | --- |
| `GET /api/messages?before=ID&limit=40&q=关键词` | 按 ID 倒序分页，搜索文字和附件名 |
| `POST /api/messages` | 创建消息 |
| `GET /api/messages/{id}` | 读取一条消息 |
| `PATCH /api/messages/{id}` | 修改文字，请求体为 `{"text":"新文字"}` |
| `DELETE /api/messages/{id}` | 删除消息，返回 204 |

创建消息的请求体：

```json
{ "client_id": "本次发送的唯一标识", "text": "文字", "attachments": ["文件 ID"], "reply_to": null }
```

用同一个 `client_id` 重试，会拿到已创建的那条消息。附件必须已通过校验，任何一个附件无效，整条消息都不会创建。

分页响应包含 `messages`、`next_before` 和 `cursor`。`next_before` 为 `null` 表示没有更早的消息。

删除消息时，附件如果还有其他消息或未发送的草稿在用，就保留，否则一起删除。

## 实时同步

`GET /api/events?after={cursor}` 返回 SSE 事件流。`cursor` 取自分页响应。断线重连时，`Last-Event-ID` 优先于 `after`。

```text
event: change
id: 42
data: {"id":42,"kind":"upsert","message_id":18}
```

`upsert` 表示重新获取这条消息，`delete` 表示移除。收到 `reset` 时重新获取分页和事件流。

## 上传

1. 浏览器计算 SHA-256，然后 `POST /api/uploads`，请求体为 `{"name":"文件名","size":字节数,"sha256":"64 位十六进制"}`。
2. 响应里的 `sha256` 不为 `null`，说明服务器已有相同内容，可以直接引用 `id`。
3. 否则 `PUT /api/uploads/{id}/chunks/{offset}` 上传分片。`offset` 是 8 MiB 的整数倍，正文长度是 `min(8 MiB, size - offset)`。分片可以并发、乱序发送。
4. `POST /api/uploads/{id}/complete`。服务器重新计算 SHA-256，一致时返回带 `sha256` 的上传对象；不一致返回 422，并清空进度。

上传对象包含 `id`、`name`、`size`、`mime`、`received`、`uploaded` 和 `sha256`。`received` 是从开头连续写入的字节数，断线后从这里继续。`uploaded` 是所有已写入分片的总字节数，只用来显示进度。

`GET /api/uploads/{id}` 查询进度。`DELETE /api/uploads/{id}` 取消还没发送的附件；已被消息引用时返回 409。

## 下载

`GET /api/files/{id}/content` 返回原文件，支持 `HEAD` 和 `Range`。加 `?download=1` 时浏览器会弹出保存。还没通过校验的文件返回 409。

`GET /api/health` 返回 `ok`，供 Docker 健康检查使用。
