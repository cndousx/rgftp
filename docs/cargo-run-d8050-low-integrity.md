## 根因：工程目录被打上了“低完整性级别(Low IL)”的沙箱标签

![image-20261201223800132](https://cruder-figure-bed.oss-cn-beijing.aliyuncs.com/markdown/2026/12/01/22-38-02-500-01a2320a-8f07-71c0-95ab-12fbcd66f5dc.png)

`D:\Code\rgftp` 这个目录（以及里面的文件）被之前某次 Codex 沙箱运行改过 ACL：

```text
icacls D:\Code\rgftp
  Everyone:(CI)(DENY)(DC)
  S-1-4-956719220-1065642627:(OI)(CI)(W,D,DC)
  ...
  tb16p\CodexSandboxUsers:(OI)(CI)(M)
  Mandatory Label\Low Mandatory Level:(OI)(CI)(NW)   <-- 关键
```

因为目录带 `Low` 强制完整性标签（并且可继承），放在这个目录里的 exe 会继承 Low 标签，运行起来就是**低完整性进程**
（用一个探测程序验证过：同一个 exe 放在 `%TEMP%` 里 integrity = `S-1-16-8192`(Medium)，放进该工程目录就变成 `S-1-16-4096`(Low)）。

于是编译链是这样的：

```text
cargo  ->  ring 的 build script（在 target\... 里，Low IL）  ->  cl.exe（继承 Low IL）
```

而 `/Z7`（生成调试信息）时 cl 需要把命令行写进调试记录，这一步要往 `%TEMP%`（Medium IL）写临时文件，
Low IL 进程写不上去，于是报：

```text
cl: 命令行 error D8050 :无法执行 c1.dll: 未能将命令行放入调试记录中
```

### 为什么 `cargo build --release` 正常，`cargo run` 失败

release profile 的 `debug = false`，cc-rs 不会给 C 代码加 `/Z7`，不需要那个调试记录，所以不会触发；
debug profile 会加 `/Z7`，就一定会踩到 Low IL 写不了 `%TEMP%` 的问题。

### 修复

```bat
:: 目录标签改回 Medium（普通权限即可）
icacls "D:\Code\rgftp" /setintegritylevel "(OI)(CI)M"

:: 删掉旧的 target（里面全是 Low 标签的产物）后重新构建
rmdir /s /q target
cargo build
cargo run
```

验证结果：

- 目录标签变成 `Medium Mandatory Level`
- `target\debug\rgftp.exe` 不再带 Low 标签
- `cargo build` 输出 `Finished dev profile`
- `cargo run` 能正常启动 `rgftp.exe`

### 建议收尾（可选，但推荐）

子目录/老文件上的 Low 标签用普通权限改不动——**把标签“提升”需要管理员权限（SeRelabelPrivilege）**。
建议用**管理员终端**清理一次，顺便把沙箱残留的 ACL（`Everyone:(DENY)(DC)`、`CodexSandboxUsers`、那几个随机 SID）也去掉：

```bat
takeown /f D:\Code\rgftp /r /d y
icacls D:\Code\rgftp /reset /t /c
icacls D:\Code\rgftp /setintegritylevel "(OI)(CI)M" /t /c
```

如果不想动权限，最省事的替代方案是：把工程 `git clone`/复制到一个**新建的普通目录**
（比如 `D:\Projects\rgftp`）再编译——新目录不会有这些标签。

### 备注

- 排查时产生的临时文件/目录已清理，`target` 已重新构建。
- `git status` 里的 `cargo run error.txt`（`AD` 状态）已从 index 恢复；`Cargo.lock` 的 `M` 只是 CRLF 换行提示，内容无差异。
- 以后用 Codex 之类的沙箱工具跑在这个目录上，还会再被打上 Low 标签，症状会复现
  （不止 Rust，其它需要写 `%TEMP%`/`%LOCALAPPDATA%` 的构建也会莫名失败）。
