---
name: bump-version
description: 发布 cloud139 新版本时，同步更新个人云库、交互库和 CLI 的版本及锁文件，根据上一版本以来的改动生成中文 GitHub Release 摘要，提交并推送版本标签。
license: MIT
compatibility: opencode
metadata:
  audience: developers
  workflow: versioning
---

## 1. 确定版本和比较范围

读取根目录 `Cargo.toml` 的 `[workspace.package].version`。个人云库、交互库和 CLI 都通过 `version.workspace = true` 继承该值。显示当前版本。如果用户尚未指定升级方式，列出 major、minor、patch 对应的新版本号供选择，升级时将低位清零。

将升级前后的版本号（不含 `v`）分别赋给 `current` 和 `next`。在修改文件前同步标签，检查目标标签尚不存在，确认当前版本标签是 HEAD 的祖先。

```bash
previous="v$current"
tag="v$next"
git fetch origin --tags
git tag --list "$tag"
git merge-base --is-ancestor "refs/tags/$previous" HEAD
git log --reverse --format='%h %s%n%b' "$previous..HEAD"
git diff --stat "$previous" HEAD
```

如果目标标签已存在，停止并报告，不覆盖标签。若历史不完整，先补齐历史。若当前版本标签缺失或不在当前分支历史中，核实上一发布版本再继续，不要猜测比较范围。

## 2. 撰写 Release 摘要

结合上述提交和相关文件的 `git diff "$previous" HEAD -- <路径>`，用简体中文写出面向 CLI 用户和库开发者的 Markdown 摘要。合并同一功能的相关提交，去掉已回退的改动。优先说明不兼容变更及迁移方法，再概括新增功能、修复和其他可感知的改进。仅有维护改动时简要说明实际变化。不要逐条照抄提交、夸大影响或包含凭据。

[Release 工作流](../../../.github/workflows/release.yml)读取标签所指提交的正文。保留下面的提交标题格式、正文首行 `## 更新内容` 和至少一条以 `- ` 开头的要点。将示例要点替换为实际摘要，末尾附上两个标签的比较链接。先向用户展示摘要和比较范围。

```bash
message=$(mktemp)
{
  printf 'chore: bump version to %s\n\n' "$tag"
  cat <<'NOTES'
## 更新内容

- 修复个人云时间戳缺少时区时文件时间偏移的问题，`sync` 现在也能识别这类修改时间。
NOTES
  printf '\n[完整变更](https://github.com/Cnotech/cloud139/compare/%s...%s)\n' "$previous" "$tag"
} > "$message"
```

## 3. 同步版本并提交

在根目录 `Cargo.toml` 中，将 `[workspace.package].version` 和 `[workspace.dependencies]` 下 `cloud139`、`cloud139-interactive` 两项的 `version` 一起更新为新版本号，保留本地 `path`。

每次升级都检查 `README.md`「以 crate 形式使用」中的 `Cargo.toml` 示例，确保 `[dependencies]` 下的 `cloud139` 使用新版本的主版本号（`${next%%.*}`）。例如，发布 `7.2.1` 时应写成 `cloud139 = "7"`。若已一致则无需修改。

更新锁文件后，核对三个包的实际版本均为目标版本。检查差异，确保仅包含本次升级的版本变更，第三方依赖升级另行处理。

```bash
cargo update --workspace
for package in cloud139 cloud139-interactive cloud139-cli; do
  package_id=$(cargo pkgid --locked -p "$package") || exit 1
  if [[ "${package_id##*@}" != "$next" ]]; then
    echo "$package 的版本与目标版本 $next 不一致" >&2
    exit 1
  fi
done
git diff HEAD -- Cargo.toml Cargo.lock README.md
git commit --only --cleanup=whitespace -F "$message" -- Cargo.toml Cargo.lock README.md
git log -1 --format=%B
```

核对提交标题和完整 Markdown 正文，确保没有额外的内部说明。若比较范围内有新提交，重新检查摘要。

## 4. 创建并推送标签

确认用户已授权发布后，原子推送当前分支和本次标签，确保分支 CI 检查时能看到标签。推送标签会触发 GitHub Release 和 crates.io 发布。

```bash
git tag "$tag"
git push --atomic origin HEAD "refs/tags/$tag"
```

任一步失败即停止，检查本地和远端状态后再处理。完成后报告新版本号、提交哈希、标签、比较范围和发布工作流状态。
