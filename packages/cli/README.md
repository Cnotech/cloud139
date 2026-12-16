# cloud139-cli

中国移动个人云盘命令行工具，支持文件管理、上传下载和单向同步。

使用 Rust 1.88 或更高版本安装。安装后的命令名为 `cloud139`。

```sh
cargo install cloud139-cli
cloud139 --help
```

登录后即可查看个人云根目录。

```sh
cloud139 login -t "<TOKEN>"
cloud139 ls /
```

请妥善保管 Token 和登录生成的 `cloud139rc.toml`。

[获取登录凭据](https://github.com/Cnotech/cloud139#登录) · [命令参考](https://github.com/Cnotech/cloud139/blob/main/docs/cli.md) · [Rust 库](https://crates.io/crates/cloud139)
