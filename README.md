# Homeclip

家庭局域网用的共享消息板。在电脑和手机的浏览器之间传文字和原文件，所有打开的页面实时同步。

没有账户和登录，只适合放在可信的家庭网络里。

## 功能

- 文字消息：保留换行和空格，可以复制、编辑、回复、删除和搜索。文字可以生成二维码给手机扫码。
- 附件：支持多文件、拖放和粘贴图片，文件大小不设上限。
- 上传：按 8 MiB 分片，每个文件 4 路并发。网络中断后自动重试，失败的文件可以手动重试。
- 秒传：浏览器先算 SHA-256。服务器已有相同内容时跳过上传，相同内容只存一份。
- 校验：上传完成后服务器重新计算 SHA-256，和浏览器的结果一致才能发送。
- 预览：图片、音视频用浏览器原生播放器，文本显示前 1 MiB，可以切换 UTF-8、GB18030 和 UTF-16。
- 下载：支持 Range 和断点续传，保留原文件名。

## 部署

构建镜像：

```sh
docker build -t homeclip:latest .
```

把 `compose.yaml` 放到部署目录，然后启动：

```sh
docker compose up -d
```

打开 `http://服务器地址:8080`。数据在 `compose.yaml` 旁的 `data/` 目录，里面有 `homeclip.sqlite3` 和 `files/`。备份时先停容器，再复制整个目录。

镜像基于 `scratch`，只含静态链接的程序和前端文件。要换端口，改 `compose.yaml` 里的 `8080:8080`。

当前版本的数据库结构和旧版不兼容。程序发现旧数据目录会拒绝启动，这时把旧的 `data/` 移走即可。

## 本地开发

需要 Rust stable 和 Node.js 22.12 以上。

```sh
npm --prefix web ci
npm --prefix web run build
cargo run
```

打开 `http://localhost:8080`。要热更新前端，另开终端运行 `npm --prefix web run dev`，Vite 会把 `/api` 转发到 8080 端口。

| 环境变量 | 默认值 | 用途 |
| --- | --- | --- |
| `HOMECLIP_BIND` | `0.0.0.0:8080` | 监听地址 |
| `HOMECLIP_DATA` | `data` | 数据目录 |
| `HOMECLIP_WEB` | `web/dist` | 前端构建目录 |
| `RUST_LOG` | `homeclip=info` | 日志级别 |

后端用 Axum、Tokio 和 SQLite，前端用 Vue 3。接口说明见 [docs/api.md](docs/api.md)。

## 测试

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cd web
npm run build
npx playwright install chromium
npm test
```

浏览器测试会自己启动一个本地服务，数据写到 `.local/`，不碰 `data/`。

## 许可证

MIT，见 [LICENSE](LICENSE)。
