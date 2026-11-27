//! 面板静态资源，编译期嵌入二进制，运行时不依赖外部文件。

pub const INDEX: &str = include_str!("../panel/index.html");
pub const CSS: &str = include_str!("../panel/panel.css");
pub const JS: &str = include_str!("../panel/app.js");
