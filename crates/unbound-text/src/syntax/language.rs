//! 语法高亮语言标识（52 种语言）与标签/扩展名解析。

/// 纯 Rust 增量语法高亮引擎支持的 52 种语言。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SyntaxLanguage {
    // 1. C-Family / Brace (15)
    Rust,
    C,
    Cpp,
    CSharp,
    Go,
    Java,
    Kotlin,
    Swift,
    Zig,
    JavaScript,
    TypeScript,
    Dart,
    Scala,
    ObjC,
    Php,
    // 2. Shader / GPU (4)
    Hlsl,
    Glsl,
    Wgsl,
    Msl,
    // 3. Hash-Comment / Script (13)
    Python,
    Shell,
    PowerShell,
    Ruby,
    Perl,
    Elixir,
    R,
    Nix,
    Dockerfile,
    Makefile,
    CMake,
    Toml,
    Yaml,
    // 4. Dash/Semicolon / Functional / DB (6)
    Sql,
    Lua,
    Haskell,
    Assembly,
    SpirvAsm,
    Batch,
    // 5. Markup / Style (5)
    Html,
    Xml,
    Css,
    LaTeX,
    Markdown,
    // 6. Data / IDL / Config (4)
    Json,
    Ini,
    Proto,
    GraphQl,
    // 7. Structured Text / Logs (4)
    Diff,
    Log,
    Csv,
    Hex,
    // 8. Fallback (1)
    #[default]
    PlainText,
}

impl SyntaxLanguage {
    /// 全部 52 种已注册语言列表（稳定顺序，便于遍历测试与下拉选择）。
    pub const ALL: [Self; 52] = [
        Self::Rust,
        Self::C,
        Self::Cpp,
        Self::CSharp,
        Self::Go,
        Self::Java,
        Self::Kotlin,
        Self::Swift,
        Self::Zig,
        Self::JavaScript,
        Self::TypeScript,
        Self::Dart,
        Self::Scala,
        Self::ObjC,
        Self::Php,
        Self::Hlsl,
        Self::Glsl,
        Self::Wgsl,
        Self::Msl,
        Self::Python,
        Self::Shell,
        Self::PowerShell,
        Self::Ruby,
        Self::Perl,
        Self::Elixir,
        Self::R,
        Self::Nix,
        Self::Dockerfile,
        Self::Makefile,
        Self::CMake,
        Self::Toml,
        Self::Yaml,
        Self::Sql,
        Self::Lua,
        Self::Haskell,
        Self::Assembly,
        Self::SpirvAsm,
        Self::Batch,
        Self::Html,
        Self::Xml,
        Self::Css,
        Self::LaTeX,
        Self::Markdown,
        Self::Json,
        Self::Ini,
        Self::Proto,
        Self::GraphQl,
        Self::Diff,
        Self::Log,
        Self::Csv,
        Self::Hex,
        Self::PlainText,
    ];

    /// 根据 Markdown 围栏语言标签或语言别名解析 [`SyntaxLanguage`]（大小写不敏感）。
    #[must_use]
    pub fn from_tag(tag: &str) -> Self {
        let trimmed = tag.trim();
        // 支持形如 "rust,ignore" 或 "ts title=foo" 的 Markdown info string，只取首段语言标识。
        let token = trimmed
            .split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '{')
            .next()
            .unwrap_or("");
        match token.to_ascii_lowercase().as_str() {
            "rs" | "rust" => Self::Rust,
            "c" | "h" => Self::C,
            "c++" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Self::Cpp,
            "c#" | "cs" | "csharp" => Self::CSharp,
            "go" | "golang" => Self::Go,
            "java" => Self::Java,
            "kt" | "kts" | "kotlin" => Self::Kotlin,
            "swift" => Self::Swift,
            "zig" => Self::Zig,
            "js" | "jsx" | "mjs" | "cjs" | "javascript" => Self::JavaScript,
            "ts" | "tsx" | "mts" | "cts" | "typescript" => Self::TypeScript,
            "dart" => Self::Dart,
            "scala" | "sc" => Self::Scala,
            "objc" | "objective-c" | "objectivec" | "m" | "mm" => Self::ObjC,
            "php" | "phtml" => Self::Php,
            "hlsl" | "fx" | "fxh" => Self::Hlsl,
            "glsl" | "vert" | "frag" | "comp" | "geom" | "tesc" | "tese" => Self::Glsl,
            "wgsl" => Self::Wgsl,
            "msl" | "metal" => Self::Msl,
            "py" | "py3" | "pyi" | "python" => Self::Python,
            "sh" | "bash" | "zsh" | "shell" | "fish" | "ksh" | "console" => Self::Shell,
            "ps1" | "psm1" | "psd1" | "pwsh" | "powershell" => Self::PowerShell,
            "rb" | "ruby" => Self::Ruby,
            "pl" | "pm" | "perl" => Self::Perl,
            "ex" | "exs" | "elixir" => Self::Elixir,
            "r" | "rlang" => Self::R,
            "nix" => Self::Nix,
            "dockerfile" | "docker" => Self::Dockerfile,
            "make" | "makefile" | "mk" | "gnumake" => Self::Makefile,
            "cmake" => Self::CMake,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            "sql" | "pgsql" | "sqlite" | "mysql" | "tsql" => Self::Sql,
            "lua" | "luau" => Self::Lua,
            "hs" | "lhs" | "haskell" => Self::Haskell,
            "asm" | "s" | "nasm" | "gas" | "assembly" => Self::Assembly,
            "spvasm" | "spirv" | "spirvasm" | "spir-v" => Self::SpirvAsm,
            "bat" | "cmd" | "batch" | "dosbatch" => Self::Batch,
            "html" | "htm" | "xhtml" => Self::Html,
            "xml" | "svg" | "xaml" | "plist" | "csproj" | "xsl" => Self::Xml,
            "css" | "scss" | "sass" | "less" => Self::Css,
            "tex" | "latex" | "sty" | "cls" => Self::LaTeX,
            "md" | "markdown" | "mdx" => Self::Markdown,
            "json" | "jsonc" | "json5" | "jsonl" => Self::Json,
            "ini" | "cfg" | "conf" | "properties" | "env" => Self::Ini,
            "proto" | "protobuf" => Self::Proto,
            "graphql" | "gql" => Self::GraphQl,
            "diff" | "patch" => Self::Diff,
            "log" | "logs" => Self::Log,
            "csv" | "tsv" => Self::Csv,
            "hex" | "hexdump" => Self::Hex,
            _ => Self::PlainText,
        }
    }

    /// 根据文件扩展名（可带或不带前导 `.`）或特殊文件名（`Dockerfile`/`Makefile`）解析语言。
    #[must_use]
    pub fn from_extension(ext: &str) -> Self {
        let cleaned = ext.trim().trim_start_matches('.');
        if cleaned.eq_ignore_ascii_case("cmakelists.txt") {
            return Self::CMake;
        }
        Self::from_tag(cleaned)
    }

    /// 返回适合界面徽章展示的规范英文语言名称。
    #[must_use]
    pub const fn display_name(&self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::CSharp => "C#",
            Self::Go => "Go",
            Self::Java => "Java",
            Self::Kotlin => "Kotlin",
            Self::Swift => "Swift",
            Self::Zig => "Zig",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Dart => "Dart",
            Self::Scala => "Scala",
            Self::ObjC => "Objective-C",
            Self::Php => "PHP",
            Self::Hlsl => "HLSL",
            Self::Glsl => "GLSL",
            Self::Wgsl => "WGSL",
            Self::Msl => "MSL",
            Self::Python => "Python",
            Self::Shell => "Shell",
            Self::PowerShell => "PowerShell",
            Self::Ruby => "Ruby",
            Self::Perl => "Perl",
            Self::Elixir => "Elixir",
            Self::R => "R",
            Self::Nix => "Nix",
            Self::Dockerfile => "Dockerfile",
            Self::Makefile => "Makefile",
            Self::CMake => "CMake",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Sql => "SQL",
            Self::Lua => "Lua",
            Self::Haskell => "Haskell",
            Self::Assembly => "Assembly",
            Self::SpirvAsm => "SPIR-V ASM",
            Self::Batch => "Batch",
            Self::Html => "HTML",
            Self::Xml => "XML",
            Self::Css => "CSS",
            Self::LaTeX => "LaTeX",
            Self::Markdown => "Markdown",
            Self::Json => "JSON",
            Self::Ini => "INI",
            Self::Proto => "Protobuf",
            Self::GraphQl => "GraphQL",
            Self::Diff => "Diff",
            Self::Log => "Log",
            Self::Csv => "CSV",
            Self::Hex => "Hex",
            Self::PlainText => "Plain Text",
        }
    }
}
