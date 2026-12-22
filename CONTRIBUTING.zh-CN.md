# 参与 DevReaper 开发

[English](CONTRIBUTING.md) · [项目介绍](README.zh-CN.md) · [DCO 1.1 原文](DCO) · [CLA v1.0 中文说明](CLA.md#简体中文)

提问、反馈问题无需签署。报告问题时，请提供操作系统、DevReaper 版本、复现步骤和预期结果。请隐去私人路径、会话 ID、令牌和控制台登录链接。

**提交拉取请求（PR）需要两项声明，文档修改也一样。** 每位作者在自己参与的每个提交中签署 DCO，并在每个 PR 中确认一次 CLA。你保留著作权，同时允许项目所有者将贡献用于 AGPL 开源版和单独授权的商业版，包括闭源版本。请先阅读两份文件，再决定是否签署。

## 1. 修改与测试

在独立分支中集中解决一个问题。涉及清理的测试请用临时目录，避免触碰用户真实数据。说明验证过程，披露第三方代码、素材、许可证和限制。雇主拥有相关权利时，请先按 [CLA](CLA.md#双方和适用范围) 确认书面授权。

修改 Rust 代码后，使用稳定版 Rust 和 Cargo 运行以下检查。

```sh
cargo fmt --all --check
cargo test --locked
```

修改界面后，请[用 Node.js 24 测试并重新构建](docs/usage.zh-CN.md#修改界面)，一并提交重新生成的 `src/mcp/monitor.html`。界面有变化时，请附上修改前后的截图。中英文文档请同步更新。

## 2. 为每个提交签署 DCO

签署[开发者来源证书 DCO 1.1](DCO)，表示你确认有权按照项目的开源许可提交相关内容。签署行及联系方式会随提交长期公开。请使用已关联 GitHub 账号的邮箱，如需保护隐私，可使用 GitHub 为你提供的完整 `noreply` 地址。暂存修改后，先核对身份再提交。

```sh
git var GIT_AUTHOR_IDENT
git var GIT_COMMITTER_IDENT
git commit -s -m "简述本次修改"
git log -1 --format=full
```

小写 `-s` 会在提交信息末尾添加提交者的 `Signed-off-by: 姓名 <邮箱>`。姓名和邮箱必须与作者一致。大写 `-S` 用于 GPG 或 SSH 签名，单独使用无法通过 DCO 检查。多人合作时，请保留每位共同作者的 `Co-authored-by` 行，以及对方亲自提供并同意使用的对应签署行。不要代签。

## 3. 在 PR 中确认 CLA

阅读 [DevReaper 贡献者许可协议 v1.0](CLA.md#简体中文)。创建 PR 后，每位同意协议的作者和共同作者都要用与提交邮箱关联的 GitHub 账号，在 PR 的 **Conversation（讨论）** 页新发一条独立评论，全文如下。

```text
我同意 DevReaper CLA v1.0，并将其适用于我在此 PR 中的贡献。
```

[中英文声明](CLA.md#authority-and-acceptance)任选一句，原样发送，不加引号、代码框或其他文字。写进 PR 描述、勾选模板、编辑旧评论或回复代码评审均不算签署。请保留原评论。同一作者在该 PR 后续提交的修订已覆盖。新增作者、新 PR 或协议升级时，需要分别确认。

## 4. 检查未通过怎么办

| 检查状态 | 处理方式 |
| --- | --- |
| `DevReaper/DCO` | 点 **Details** 查看出错的提交 ID，逐个核对作者、共同作者与提交信息末尾的签署行。 |
| `DevReaper/CLA` | 确认提交邮箱已关联 GitHub 账号。缺签的作者需各自新发确认评论。删除或编辑签署评论会触发复查。 |
| 等待中或没有结果 | 查看最新的 **Contribution signatures** 运行记录。数据不完整或检查期间 PR 有更新时不会通过。等提交稳定后，必要时重新运行。 |

如果**仅自己最新的一次提交**漏签，确认 Git 身份与作者一致、暂存区没有无关修改，再运行 `git commit --amend --no-edit -s`。更早的提交可以通过交互式变基逐个修改自己的提交。重写已推送的历史前请先和合作者协调。个人分支改写后可用 `git push --force-with-lease` 推送。其他作者的提交由本人修正。

合并提交和自动化生成的提交也会检查。未关联账号的身份或机器人无法通过这套流程作出个人确认。遇到账号或权属问题，请先[联系维护者](mailto:shy3130@qq.com)。请勿为了通过检查改写他人署名。

## 维护者设置

1. 将[工作流](.github/workflows/contributions.yml)、[检查脚本](.github/scripts/check_contributions.py)和协议放到上游默认分支，启用 GitHub Actions。工作流使用内置令牌，只读取 PR 元数据，不运行 PR 代码。需要仓库内容和拉取请求的读取权限，以及提交状态的写入权限。
2. 让测试 PR 先产生两项状态。在 **Settings → Rules → Rulesets** 为受保护分支启用必须通过 PR 合并，并把 **`DevReaper/DCO`** 和 **`DevReaper/CLA`** 都设为必需检查。可指定来源时选择 GitHub Actions。规则生效前，检查失败能提示问题，未必阻止合并。
3. 复核作者、权属和第三方许可。自动检查只能核对声明与账号，无法证明实际著作权归属或雇主授权。合并前请保存协议版本、PR、账号 ID、签署评论、时间和审阅过的提交 ID。工作流摘要提供核对链接，Actions 日志有保留期限。
4. 协议条款发生变化时，同步更新版本号、签署用语、两份贡献指南、PR 模板和检查脚本，重新检查尚未合并的 PR。本地验证命令为 `python3 -I -B -m unittest discover -s .github/scripts`。
