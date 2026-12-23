# marqdo-view Release 合同

本文件记录 `marqdo-view` 正式发行的身份、资产、平台矩阵与 MQDH 消费合同。
发布是维护者的人工批准动作；仓库 CI 只验证候选并通知根对账，不自动 tag、
不自动上传、不自动发布。

## 0. Current baseline (2026-12-12)

Current beta: `marqdo-view 3.1.1-beta.3` against CLI `3.1.1-beta.2`, consuming
the versionless `marqdo.analysis` and `marqdo.observation` contracts and
declaring `requires.protocols`. Section 1 below records the superseded 0.3.0
candidate and is historical.

## 1. 历史候选身份（0.3.0 / rc.6 与 3.1.1-beta.1；已被 §0 取代）

| 项 | 值 |
|---|---|
| 产品 | `marqdo-view` |
| 版本 | `3.1.1-beta.1` |
| 当前候选源码 | 合并后的 `master`（以 tag 提交为准）；构建时用 `MARQDO_BUILD_SOURCE_SHA` 嵌入 |
| 冻结 CLI（历史行，rc.6） | `marqdo 3.0.0-rc.6`，源码 `63776735e924ade279cdf59d5c733dc24bfdabbb`；当前 CLI 见 §0 |
| CLI 归档 | `marqdo-3.0.0-rc.6-x86_64-unknown-linux-gnu.tar.gz`，SHA-256 `8dc0b006302e03c23451b8ea9f8a0fcdae8bf67c80c546bee2434bf69755bfe3` |
| CLI 二进制 | SHA-256 `4f12e6b8a2edb327c0d9ab6165f74e8e88a01b05350527e3aade6f52d4f7a06c` |
| Stdlib Bundle | `marqdo-stdlib 0.2.0`，tree `sha256:db905508dde89763b9d43b47fc5d52c6a1d5445a91f3c86a550ced43e8aac9d7` |
| 协议 | `marqdo.cli-tool` + `requires.protocols`；无版本 `marqdo.analysis` / `marqdo.observation` |
| 平台 | Linux x86_64 / glibc ≥ 2.39 |

CLI 身份必须来自固定制品（tag/归档 SHA-256），不能使用浮动 rc 标签。

## 2. 版本输出合同

```sh
marqdo-view -V        # marqdo-view 3.1.1-beta.3
marqdo-view --version # marqdo-view 3.1.1-beta.3 (source <40-hex commit|dev>)
```

`--version` 的长版本由构建期 `MARQDO_BUILD_SOURCE_SHA` 决定：release 构建必须
嵌入 tag 提交；开发构建诚实显示 `dev`。MQDH/发行记录用长版本核对 View SHA，
不得从目录名或文件名推断。

## 3. 平台矩阵

| 平台 | 状态 | 证据 |
|---|---|---|
| Linux x86_64 / glibc ≥ 2.39 | **supported** | `scripts/acceptance.sh` G01–G12 + Rust 测试 + 真实 Chromium/导出/Tool 冷安装；见 `docs/evidence/` 中绑定 CLI SHA 的 manifest |
| Linux aarch64 | **unsupported** | 无 runner/产物 |
| macOS arm64 | **build-verified** | GitHub Actions `macos-15` 原生构建、Rust 测试与 cold-install smoke；浏览器/字体/离线主题尚未验收 |
| Windows x86_64 | **build-verified** | GitHub Actions `windows-2022` 原生构建、lib/bin 测试与 cold-install smoke；完整浏览器验收尚未运行 |

`UNVERIFIED` 不等于支持；只有同 SHA manifest 为 PASS 的平台才可写 supported。
GitHub Actions 的 candidate/release run 使用真实 Chromium；浏览器结果不能以 mock 替代。
Windows x86_64 与 macOS arm64 资产由 GitHub Actions 原生 runner 构建并通过平台 cold-install smoke，
按发行政策记为 `build-verified`，不进入 `supported` 或普通用户推荐范围。

## 4. 发布资产合同

`scripts/package.sh` 产出的正式资产：

| 资产 | 内容 |
|---|---|
| `marqdo-view/` Tool bundle | `bin/marqdo-view` + `tool.json`（CLI Tool revision 1） |
| `marqdo-view-<version>-<target>.tar.gz` | 上述 bundle 的归档 |
| `...tar.gz.sha256` | 归档 SHA-256 |
| Release 记录 | 版本、tag、源码 SHA、平台、资产名、SHA-256、CLI SHA/归档摘要、测试结果、已知问题、破坏性变更 |

不可变规则：tag 与资产只增不改；同 tag 重传必须字节一致；失败保留日志并用新候选
重发；资产不得包含凭据、构建机绝对路径或用户数据。

## 5. 同一 SHA 门禁与发布流程

1. 候选提交通过 GitHub Actions `candidate`（`component-ci`）与真实 Chromium 浏览器验收，并由
   `scripts/acceptance.sh` 生成绑定 CLI SHA 的 G01–G12 manifest；同 SHA 的 run/job 是唯一 CI 证据。
2. MQDH 用固定 View Release（tag + 资产 SHA-256）完成阅读桥/静态导出，记录
   View SHA + MQDH SHA；本地临时构建不计入。
3. 维护者批准后由公共 `marqdo-tool` 的 `release.yml` 在受保护 environment 按
   `view-v<version>` 打 tag、上传资产并匿名回读；Gitee 由 `mirror.yml` 镜像同一 tag 与原始字节。
4. 发布后匿名回读资产并校验 size/SHA-256、`--version` 长版本与 tag 提交一致；
   发布事实与真实 run/job 记录在该版本 Release 与内部工单，不手工改写公共投影。

## 6. MQDH 消费合同

- 只消费公开 Tool bundle/资产与公开协议：Analysis 3、Observation 1、CLI Tool 1。
- 静态导出必须绑定已发生运行的 Observation（`export --observation --run-id`），
  禁止再次执行或自渲染结果；只读阅读用 `export --embed`。
- 不在 View 内实现 MQDH 业务、更新器、安装器或反馈后端；MQDH 不得依赖 View
  私有结构或相对路径。
- 已知限制与 `UNVERIFIED` 项必须出现在 Release 记录中。

## 7. 已知问题 / 未验证

- 正式 Release/tag 由维护者在冻结 SHA 上批准；发布事实以 GitHub Release、
  `release-identity.txt` 与匿名回读证据为准。本文件是发布合同，不是发布声明。
- MQDH 同候选集成复验与评审分：未执行（消费者仓负责）。
- macOS arm64 / Windows x86_64：`build-verified`，不声明 `supported`，不进入普通用户推荐。
- 真实浏览器 Playwright 验收在当前候选的 Chromium 环境执行；未运行的平台或门禁
  必须保持 `UNVERIFIED`，不得用 Rust 测试冒充。
