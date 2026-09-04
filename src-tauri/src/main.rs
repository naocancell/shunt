// 在 Windows 发布模式下隐藏后台黑框控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    my_git_backend::run();
}
