//! Shunt 桌面端构建脚本：在 Windows 目标平台嵌入应用图标（资源 ID = 1，供资源管理器、任务栏与 GPUI 窗口加载）与版本元数据。

fn main() {
    println!("cargo:rerun-if-changed=assets/shunt.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    // embed-resource 会自动识别 CARGO_CFG_TARGET_OS；非 Windows 目标返回 NotWindows 并安全跳过
    embed_resource::compile(
        "assets/shunt.rc",
        embed_resource::ParamsIncludeDirs(&["assets"]),
    )
    .manifest_optional()
    .expect("编译 Shunt Windows 图标与版本资源失败");
}
