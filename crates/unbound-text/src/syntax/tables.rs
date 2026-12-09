//! 52 种语言的声明式静态词法规范与编译期严格字典序关键字表。
//!
//! 所有静态切片均按 UTF-8 字节序严格递增排列，运行时直接通过 `slice::binary_search`
//! 以 `O(log k)` 零堆分配查询，避免任何运行期 `HashMap` 初始化开销。

use super::language::SyntaxLanguage;

/// 词法扫描家族分类（8 大可复用扫描路径）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum LexerFamily {
    CFamily,
    HashScript,
    DashSemi,
    Markup,
    Css,
    LaTeX,
    Markdown,
    Json,
    Ini,
    Diff,
    Log,
    Csv,
    Hex,
    PlainText,
}

/// 单语言声明式词法规格表。
#[derive(Copy, Clone, Debug)]
pub(crate) struct LanguageSpec {
    pub family: LexerFamily,
    pub keywords: &'static [&'static str],
    pub control_flow: &'static [&'static str],
    pub types: &'static [&'static str],
    pub constants: &'static [&'static str],
    pub case_insensitive: bool,
    pub nested_block_comments: bool,
    pub rust_raw_strings: bool,
    pub backtick_strings: bool,
    pub triple_quotes: bool,
    pub hash_preprocessor: bool,
    pub at_attributes: bool,
    pub dollar_vars: bool,
    pub dash_comments: bool,
    pub semi_comments: bool,
    pub slash_comments: bool,
    pub hash_comments: bool,
    pub lua_long_brackets: bool,
    pub haskell_block_comments: bool,
    pub powershell_block_comments: bool,
    pub batch_comments: bool,
    pub spirv_ssa: bool,
}

impl LanguageSpec {
    const fn base(family: LexerFamily) -> Self {
        Self {
            family,
            keywords: &[],
            control_flow: &[],
            types: &[],
            constants: &[],
            case_insensitive: false,
            nested_block_comments: false,
            rust_raw_strings: false,
            backtick_strings: false,
            triple_quotes: false,
            hash_preprocessor: false,
            at_attributes: false,
            dollar_vars: false,
            dash_comments: false,
            semi_comments: false,
            slash_comments: false,
            hash_comments: false,
            lua_long_brackets: false,
            haskell_block_comments: false,
            powershell_block_comments: false,
            batch_comments: false,
            spirv_ssa: false,
        }
    }
}

const RUST_KW: &[&str] = &[
    "Self", "as", "async", "const", "crate", "dyn", "enum", "extern", "fn", "impl", "in", "let",
    "mod", "move", "mut", "pub", "ref", "self", "static", "struct", "super", "trait", "type",
    "unsafe", "use", "where",
];

const RUST_CF: &[&str] = &[
    "await", "break", "continue", "else", "for", "if", "loop", "match", "return", "while", "yield",
];

const RUST_TY: &[&str] = &[
    "Arc", "Box", "Cow", "Option", "Rc", "Result", "String", "Vec", "bool", "char", "f32", "f64",
    "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128", "u16", "u32", "u64", "u8", "usize",
];

const RUST_CONST: &[&str] = &["Err", "None", "Ok", "Some", "false", "true"];

const C_KW: &[&str] = &[
    "auto", "const", "enum", "extern", "inline", "register", "restrict", "signed", "sizeof",
    "static", "struct", "typedef", "union", "unsigned", "volatile",
];

const C_CF: &[&str] = &[
    "break", "case", "continue", "default", "do", "else", "for", "goto", "if", "return", "switch",
    "while",
];

const C_TY: &[&str] = &[
    "bool",
    "char",
    "double",
    "float",
    "int",
    "int16_t",
    "int32_t",
    "int64_t",
    "int8_t",
    "long",
    "ptrdiff_t",
    "short",
    "size_t",
    "ssize_t",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "uint8_t",
    "void",
];

const C_CONST: &[&str] = &["EOF", "NULL", "false", "nullptr", "true"];

const CPP_KW: &[&str] = &[
    "alignas",
    "alignof",
    "auto",
    "class",
    "concept",
    "const",
    "consteval",
    "constexpr",
    "constinit",
    "decltype",
    "delete",
    "enum",
    "explicit",
    "export",
    "extern",
    "friend",
    "inline",
    "module",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "operator",
    "override",
    "private",
    "protected",
    "public",
    "requires",
    "sizeof",
    "static",
    "static_assert",
    "struct",
    "template",
    "this",
    "thread_local",
    "typedef",
    "typename",
    "union",
    "using",
    "virtual",
    "volatile",
];

const CPP_CF: &[&str] = &[
    "break",
    "case",
    "catch",
    "co_await",
    "co_return",
    "co_yield",
    "continue",
    "default",
    "do",
    "else",
    "for",
    "goto",
    "if",
    "return",
    "switch",
    "throw",
    "try",
    "while",
];

const CPP_TY: &[&str] = &[
    "bool",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "double",
    "float",
    "int",
    "int16_t",
    "int32_t",
    "int64_t",
    "int8_t",
    "long",
    "short",
    "size_t",
    "std",
    "string",
    "string_view",
    "uint16_t",
    "uint32_t",
    "uint64_t",
    "uint8_t",
    "unique_ptr",
    "vector",
    "void",
    "wchar_t",
];

const CPP_CONST: &[&str] = &["NULL", "false", "nullptr", "true"];

const CSHARP_KW: &[&str] = &[
    "abstract",
    "as",
    "async",
    "base",
    "class",
    "const",
    "delegate",
    "enum",
    "event",
    "explicit",
    "extern",
    "fixed",
    "get",
    "implicit",
    "in",
    "init",
    "interface",
    "internal",
    "is",
    "lock",
    "namespace",
    "new",
    "operator",
    "out",
    "override",
    "params",
    "partial",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "required",
    "sealed",
    "set",
    "sizeof",
    "stackalloc",
    "static",
    "struct",
    "this",
    "typeof",
    "unchecked",
    "unsafe",
    "using",
    "var",
    "virtual",
    "volatile",
    "where",
];

const CSHARP_CF: &[&str] = &[
    "await", "break", "case", "catch", "continue", "default", "do", "else", "finally", "for",
    "foreach", "goto", "if", "return", "switch", "throw", "try", "when", "while", "yield",
];

const CSHARP_TY: &[&str] = &[
    "Action", "Func", "List", "Span", "Task", "bool", "byte", "char", "decimal", "double",
    "dynamic", "float", "int", "long", "nint", "nuint", "object", "sbyte", "short", "string",
    "uint", "ulong", "ushort", "void",
];

const CSHARP_CONST: &[&str] = &["false", "null", "true"];

const GO_KW: &[&str] = &[
    "chan",
    "const",
    "func",
    "import",
    "interface",
    "map",
    "package",
    "struct",
    "type",
    "var",
];

const GO_CF: &[&str] = &[
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "go",
    "goto",
    "if",
    "range",
    "return",
    "select",
    "switch",
];

const GO_TY: &[&str] = &[
    "any",
    "bool",
    "byte",
    "comparable",
    "complex128",
    "complex64",
    "error",
    "float32",
    "float64",
    "int",
    "int16",
    "int32",
    "int64",
    "int8",
    "rune",
    "string",
    "uint",
    "uint16",
    "uint32",
    "uint64",
    "uint8",
    "uintptr",
];

const GO_CONST: &[&str] = &["false", "iota", "nil", "true"];

const JAVA_KW: &[&str] = &[
    "abstract",
    "class",
    "enum",
    "extends",
    "final",
    "implements",
    "import",
    "instanceof",
    "interface",
    "native",
    "new",
    "package",
    "permits",
    "private",
    "protected",
    "public",
    "record",
    "sealed",
    "static",
    "strictfp",
    "super",
    "synchronized",
    "this",
    "throws",
    "transient",
    "var",
    "volatile",
];

const JAVA_CF: &[&str] = &[
    "assert", "break", "case", "catch", "continue", "default", "do", "else", "finally", "for",
    "if", "return", "switch", "throw", "try", "while", "yield",
];

const JAVA_TY: &[&str] = &[
    "Boolean", "Double", "Integer", "List", "Map", "Object", "Optional", "Set", "String",
    "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
];

const JAVA_CONST: &[&str] = &["false", "null", "true"];

const KOTLIN_KW: &[&str] = &[
    "abstract",
    "actual",
    "annotation",
    "as",
    "by",
    "class",
    "companion",
    "const",
    "constructor",
    "crossinline",
    "data",
    "enum",
    "expect",
    "external",
    "final",
    "fun",
    "get",
    "import",
    "in",
    "infix",
    "init",
    "inline",
    "inner",
    "interface",
    "internal",
    "is",
    "lateinit",
    "noinline",
    "object",
    "open",
    "operator",
    "out",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "reified",
    "sealed",
    "set",
    "super",
    "suspend",
    "tailrec",
    "this",
    "typealias",
    "val",
    "var",
    "vararg",
    "where",
];

const KOTLIN_CF: &[&str] = &[
    "break", "catch", "continue", "do", "else", "finally", "for", "if", "return", "throw", "try",
    "when", "while",
];

const KOTLIN_TY: &[&str] = &[
    "Any", "Array", "Boolean", "Byte", "Char", "Double", "Float", "Int", "List", "Long", "Map",
    "Nothing", "Set", "Short", "String", "Unit",
];

const KOTLIN_CONST: &[&str] = &["false", "null", "true"];

const SWIFT_KW: &[&str] = &[
    "Self",
    "actor",
    "as",
    "associatedtype",
    "async",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "in",
    "indirect",
    "infix",
    "init",
    "inout",
    "internal",
    "is",
    "isolated",
    "let",
    "mutating",
    "nonisolated",
    "open",
    "operator",
    "override",
    "postfix",
    "prefix",
    "private",
    "protocol",
    "public",
    "rethrows",
    "self",
    "some",
    "static",
    "struct",
    "subscript",
    "super",
    "throws",
    "typealias",
    "var",
    "weak",
    "where",
];

const SWIFT_CF: &[&str] = &[
    "await",
    "break",
    "case",
    "catch",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "repeat",
    "return",
    "switch",
    "throw",
    "try",
    "while",
];

const SWIFT_TY: &[&str] = &[
    "Any",
    "Array",
    "Bool",
    "Character",
    "Dictionary",
    "Double",
    "Float",
    "Int",
    "Int32",
    "Int64",
    "Optional",
    "Result",
    "Set",
    "String",
    "UInt",
    "Void",
];

const SWIFT_CONST: &[&str] = &["false", "nil", "true"];

const ZIG_KW: &[&str] = &[
    "addrspace",
    "align",
    "allowzero",
    "and",
    "asm",
    "async",
    "comptime",
    "const",
    "enum",
    "errdefer",
    "error",
    "export",
    "extern",
    "fn",
    "inline",
    "linksection",
    "noalias",
    "nosuspend",
    "opaque",
    "or",
    "packed",
    "pub",
    "struct",
    "test",
    "threadlocal",
    "union",
    "var",
    "volatile",
];

const ZIG_CF: &[&str] = &[
    "await", "break", "catch", "continue", "defer", "else", "for", "if", "orelse", "resume",
    "return", "suspend", "switch", "try", "while",
];

const ZIG_TY: &[&str] = &[
    "anyerror",
    "anyframe",
    "anyopaque",
    "anytype",
    "bool",
    "c_int",
    "comptime_float",
    "comptime_int",
    "f16",
    "f32",
    "f64",
    "i16",
    "i32",
    "i64",
    "i8",
    "isize",
    "noreturn",
    "type",
    "u16",
    "u32",
    "u64",
    "u8",
    "usize",
    "void",
];

const ZIG_CONST: &[&str] = &["false", "null", "true", "undefined"];

const JS_KW: &[&str] = &[
    "as",
    "async",
    "class",
    "const",
    "debugger",
    "delete",
    "export",
    "extends",
    "from",
    "function",
    "get",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "of",
    "set",
    "static",
    "super",
    "this",
    "typeof",
    "var",
    "void",
];

const JS_CF: &[&str] = &[
    "await", "break", "case", "catch", "continue", "default", "do", "else", "finally", "for", "if",
    "return", "switch", "throw", "try", "while", "with", "yield",
];

const JS_TY: &[&str] = &[
    "Array",
    "BigInt",
    "Boolean",
    "Date",
    "Error",
    "Function",
    "Map",
    "Math",
    "Number",
    "Object",
    "Promise",
    "RegExp",
    "Set",
    "String",
    "Symbol",
    "Uint8Array",
];

const JS_CONST: &[&str] = &["Infinity", "NaN", "false", "null", "true", "undefined"];

const TS_KW: &[&str] = &[
    "abstract",
    "as",
    "asserts",
    "async",
    "class",
    "const",
    "declare",
    "delete",
    "enum",
    "export",
    "extends",
    "from",
    "function",
    "get",
    "implements",
    "import",
    "in",
    "infer",
    "instanceof",
    "interface",
    "is",
    "keyof",
    "let",
    "module",
    "namespace",
    "new",
    "of",
    "override",
    "private",
    "protected",
    "public",
    "readonly",
    "satisfies",
    "set",
    "static",
    "super",
    "this",
    "type",
    "typeof",
    "var",
    "void",
];

const TS_TY: &[&str] = &[
    "Array", "BigInt", "Boolean", "Date", "Error", "Map", "Number", "Object", "Partial", "Promise",
    "Readonly", "Record", "Required", "Set", "String", "any", "bigint", "boolean", "never",
    "number", "object", "string", "symbol", "unknown",
];

const DART_KW: &[&str] = &[
    "abstract",
    "as",
    "async",
    "base",
    "class",
    "const",
    "covariant",
    "deferred",
    "enum",
    "export",
    "extends",
    "extension",
    "external",
    "factory",
    "final",
    "get",
    "hide",
    "implements",
    "import",
    "in",
    "interface",
    "is",
    "late",
    "library",
    "mixin",
    "new",
    "on",
    "operator",
    "part",
    "required",
    "sealed",
    "set",
    "show",
    "static",
    "super",
    "sync",
    "this",
    "typedef",
    "var",
    "with",
];

const DART_CF: &[&str] = &[
    "assert", "await", "break", "case", "catch", "continue", "default", "do", "else", "finally",
    "for", "if", "rethrow", "return", "switch", "throw", "try", "when", "while", "yield",
];

const DART_TY: &[&str] = &[
    "Future", "Iterable", "List", "Map", "Object", "Set", "Stream", "String", "bool", "double",
    "dynamic", "int", "num", "void",
];

const DART_CONST: &[&str] = &["false", "null", "true"];

const SCALA_KW: &[&str] = &[
    "abstract",
    "class",
    "def",
    "derives",
    "end",
    "enum",
    "export",
    "extends",
    "extension",
    "final",
    "given",
    "implicit",
    "import",
    "inline",
    "lazy",
    "new",
    "object",
    "opaque",
    "open",
    "override",
    "package",
    "private",
    "protected",
    "sealed",
    "super",
    "this",
    "trait",
    "transparent",
    "type",
    "using",
    "val",
    "var",
    "with",
];

const SCALA_CF: &[&str] = &[
    "case", "catch", "do", "else", "finally", "for", "if", "match", "return", "then", "throw",
    "try", "while", "yield",
];

const SCALA_TY: &[&str] = &[
    "Any", "AnyRef", "AnyVal", "Boolean", "Byte", "Char", "Double", "Either", "Float", "Int",
    "List", "Long", "Map", "Nothing", "Option", "Seq", "Set", "Short", "String", "Unit", "Vector",
];

const SCALA_CONST: &[&str] = &["None", "Some", "false", "null", "true"];

const OBJC_KW: &[&str] = &[
    "auto",
    "const",
    "enum",
    "extern",
    "inline",
    "nonatomic",
    "readonly",
    "readwrite",
    "retain",
    "sizeof",
    "static",
    "strong",
    "struct",
    "typedef",
    "union",
    "volatile",
    "weak",
];

const OBJC_TY: &[&str] = &[
    "BOOL",
    "CGFloat",
    "CGRect",
    "NSArray",
    "NSDictionary",
    "NSInteger",
    "NSObject",
    "NSString",
    "NSUInteger",
    "SEL",
    "char",
    "double",
    "float",
    "id",
    "instancetype",
    "int",
    "long",
    "void",
];

const OBJC_CONST: &[&str] = &["NO", "NULL", "YES", "false", "nil", "nullptr", "true"];

const PHP_KW: &[&str] = &[
    "abstract",
    "as",
    "class",
    "clone",
    "const",
    "declare",
    "echo",
    "enum",
    "extends",
    "final",
    "fn",
    "function",
    "global",
    "implements",
    "include",
    "include_once",
    "instanceof",
    "interface",
    "namespace",
    "new",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "require_once",
    "static",
    "trait",
    "use",
    "var",
];

const PHP_CF: &[&str] = &[
    "break", "case", "catch", "continue", "default", "do", "else", "elseif", "finally", "for",
    "foreach", "goto", "if", "match", "return", "switch", "throw", "try", "while", "yield",
];

const PHP_TY: &[&str] = &[
    "array", "bool", "callable", "float", "int", "iterable", "mixed", "never", "object", "self",
    "string", "void",
];

const PHP_CONST: &[&str] = &["FALSE", "NULL", "TRUE", "false", "null", "true"];

const HLSL_KW: &[&str] = &[
    "Buffer",
    "cbuffer",
    "const",
    "extern",
    "groupshared",
    "in",
    "inline",
    "inout",
    "namespace",
    "nointerpolation",
    "out",
    "packoffset",
    "precise",
    "register",
    "row_major",
    "shared",
    "static",
    "struct",
    "tbuffer",
    "typedef",
    "uniform",
    "unorm",
    "volatile",
];

const HLSL_TY: &[&str] = &[
    "RWBuffer",
    "RWStructuredBuffer",
    "RWTexture2D",
    "SamplerComparisonState",
    "SamplerState",
    "StructuredBuffer",
    "Texture1D",
    "Texture2D",
    "Texture2DArray",
    "Texture3D",
    "TextureCube",
    "bool",
    "bool2",
    "bool3",
    "bool4",
    "double",
    "float",
    "float2",
    "float2x2",
    "float3",
    "float3x3",
    "float4",
    "float4x4",
    "half",
    "half2",
    "half3",
    "half4",
    "int",
    "int2",
    "int3",
    "int4",
    "matrix",
    "min16float",
    "uint",
    "uint2",
    "uint3",
    "uint4",
    "void",
];

const HLSL_CONST: &[&str] = &[
    "SV_Depth",
    "SV_DispatchThreadID",
    "SV_GroupID",
    "SV_GroupIndex",
    "SV_GroupThreadID",
    "SV_InstanceID",
    "SV_Position",
    "SV_Target",
    "SV_Target0",
    "SV_VertexID",
    "false",
    "true",
];

const GLSL_KW: &[&str] = &[
    "attribute",
    "binding",
    "buffer",
    "centroid",
    "coherent",
    "const",
    "flat",
    "highp",
    "in",
    "inout",
    "invariant",
    "layout",
    "location",
    "lowp",
    "mediump",
    "noperspective",
    "out",
    "patch",
    "precise",
    "push_constant",
    "readonly",
    "restrict",
    "sample",
    "set",
    "shared",
    "smooth",
    "std140",
    "std430",
    "struct",
    "uniform",
    "varying",
    "volatile",
    "writeonly",
];

const GLSL_CF: &[&str] = &[
    "break", "case", "continue", "default", "discard", "do", "else", "for", "if", "return",
    "switch", "while",
];

const GLSL_TY: &[&str] = &[
    "bool",
    "bvec2",
    "bvec3",
    "bvec4",
    "dmat2",
    "dmat3",
    "dmat4",
    "double",
    "dvec2",
    "dvec3",
    "dvec4",
    "float",
    "image2D",
    "int",
    "isampler2D",
    "ivec2",
    "ivec3",
    "ivec4",
    "mat2",
    "mat3",
    "mat4",
    "sampler1D",
    "sampler2D",
    "sampler2DArray",
    "sampler3D",
    "samplerCube",
    "uint",
    "usampler2D",
    "uvec2",
    "uvec3",
    "uvec4",
    "vec2",
    "vec3",
    "vec4",
    "void",
];

const GLSL_CONST: &[&str] = &[
    "false",
    "gl_FragCoord",
    "gl_GlobalInvocationID",
    "gl_InstanceIndex",
    "gl_Position",
    "gl_VertexIndex",
    "true",
];

const WGSL_KW: &[&str] = &[
    "alias",
    "const",
    "const_assert",
    "diagnostic",
    "enable",
    "fn",
    "let",
    "override",
    "private",
    "read",
    "read_write",
    "requires",
    "storage",
    "struct",
    "uniform",
    "var",
    "workgroup",
];

const WGSL_CF: &[&str] = &[
    "break",
    "case",
    "continue",
    "continuing",
    "default",
    "discard",
    "else",
    "fallthrough",
    "for",
    "if",
    "loop",
    "return",
    "switch",
    "while",
];

const WGSL_TY: &[&str] = &[
    "array",
    "atomic",
    "bool",
    "f16",
    "f32",
    "i32",
    "mat2x2",
    "mat3x3",
    "mat4x4",
    "ptr",
    "sampler",
    "sampler_comparison",
    "texture_1d",
    "texture_2d",
    "texture_2d_array",
    "texture_3d",
    "texture_cube",
    "texture_depth_2d",
    "texture_storage_2d",
    "u32",
    "vec2",
    "vec2f",
    "vec2i",
    "vec2u",
    "vec3",
    "vec3f",
    "vec3i",
    "vec3u",
    "vec4",
    "vec4f",
    "vec4i",
    "vec4u",
];

const WGSL_CONST: &[&str] = &["false", "true"];

const MSL_KW: &[&str] = &[
    "class",
    "const",
    "constant",
    "constexpr",
    "device",
    "enum",
    "fragment",
    "inline",
    "kernel",
    "namespace",
    "private",
    "public",
    "static",
    "struct",
    "template",
    "thread",
    "threadgroup",
    "typedef",
    "typename",
    "using",
    "vertex",
];

const MSL_TY: &[&str] = &[
    "bool",
    "char",
    "float",
    "float2",
    "float2x2",
    "float3",
    "float3x3",
    "float4",
    "float4x4",
    "half",
    "half2",
    "half3",
    "half4",
    "int",
    "int2",
    "int3",
    "int4",
    "sampler",
    "short",
    "texture1d",
    "texture2d",
    "texture2d_array",
    "texture3d",
    "texturecube",
    "uchar",
    "uint",
    "uint2",
    "uint3",
    "uint4",
    "ushort",
    "void",
];

const MSL_CONST: &[&str] = &["false", "nullptr", "true"];

const PY_KW: &[&str] = &[
    "and", "as", "async", "class", "def", "del", "from", "global", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "self", "with",
];

const PY_CF: &[&str] = &[
    "assert", "await", "break", "case", "continue", "elif", "else", "except", "finally", "for",
    "if", "match", "pass", "raise", "return", "try", "while", "yield",
];

const PY_TY: &[&str] = &[
    "Any",
    "Callable",
    "Dict",
    "List",
    "Optional",
    "Sequence",
    "Set",
    "Tuple",
    "Union",
    "bool",
    "bytes",
    "dict",
    "float",
    "frozenset",
    "int",
    "list",
    "object",
    "set",
    "str",
    "tuple",
];

const PY_CONST: &[&str] = &["Ellipsis", "False", "None", "NotImplemented", "True"];

const SH_KW: &[&str] = &[
    "alias", "declare", "eval", "exec", "export", "function", "local", "readonly", "set", "shift",
    "source", "trap", "typeset", "unset",
];

const SH_CF: &[&str] = &[
    "break", "case", "continue", "do", "done", "elif", "else", "esac", "exit", "fi", "for", "if",
    "in", "return", "select", "then", "until", "while",
];

const SH_CONST: &[&str] = &["false", "true"];

const PS_KW: &[&str] = &[
    "begin",
    "class",
    "data",
    "dynamicparam",
    "end",
    "enum",
    "filter",
    "function",
    "hidden",
    "in",
    "param",
    "process",
    "static",
    "using",
    "workflow",
];

const PS_CF: &[&str] = &[
    "break", "catch", "continue", "do", "else", "elseif", "exit", "finally", "for", "foreach",
    "if", "return", "switch", "throw", "trap", "try", "until", "while",
];

const PS_TY: &[&str] = &[
    "array",
    "bool",
    "byte",
    "char",
    "datetime",
    "decimal",
    "double",
    "hashtable",
    "int",
    "long",
    "object",
    "pscustomobject",
    "string",
    "void",
];

const PS_CONST: &[&str] = &["false", "null", "true"];

const RUBY_KW: &[&str] = &[
    "alias", "and", "class", "def", "defined?", "end", "in", "module", "not", "or", "self",
    "super", "undef",
];

const RUBY_CF: &[&str] = &[
    "BEGIN", "END", "begin", "break", "case", "do", "else", "elsif", "ensure", "for", "if", "next",
    "redo", "rescue", "retry", "return", "then", "unless", "until", "when", "while", "yield",
];

const RUBY_TY: &[&str] = &[
    "Array", "Float", "Hash", "Integer", "Object", "Proc", "Range", "Regexp", "String", "Symbol",
];

const RUBY_CONST: &[&str] = &["false", "nil", "true"];

const PERL_KW: &[&str] = &[
    "local", "my", "our", "package", "require", "state", "sub", "use",
];

const PERL_CF: &[&str] = &[
    "continue", "die", "do", "else", "elsif", "eval", "for", "foreach", "given", "goto", "if",
    "last", "next", "redo", "return", "unless", "until", "when", "while",
];

const PERL_CONST: &[&str] = &["undef"];

const ELIXIR_KW: &[&str] = &[
    "alias",
    "and",
    "def",
    "defdelegate",
    "defexception",
    "defimpl",
    "defmacro",
    "defmacrop",
    "defmodule",
    "defp",
    "defprotocol",
    "defstruct",
    "end",
    "fn",
    "import",
    "in",
    "not",
    "or",
    "quote",
    "require",
    "unquote",
    "use",
];

const ELIXIR_CF: &[&str] = &[
    "after", "case", "catch", "cond", "do", "else", "for", "if", "raise", "receive", "rescue",
    "throw", "try", "unless", "when", "with",
];

const ELIXIR_CONST: &[&str] = &["false", "nil", "true"];

const R_KW: &[&str] = &["function", "in", "library", "require"];

const R_CF: &[&str] = &[
    "break", "else", "for", "if", "next", "repeat", "return", "while",
];

const R_TY: &[&str] = &[
    "character",
    "complex",
    "data.frame",
    "factor",
    "integer",
    "list",
    "logical",
    "matrix",
    "numeric",
    "vector",
];

const R_CONST: &[&str] = &["F", "FALSE", "Inf", "NA", "NULL", "NaN", "T", "TRUE"];

const NIX_KW: &[&str] = &[
    "builtins", "import", "in", "inherit", "let", "or", "rec", "with",
];

const NIX_CF: &[&str] = &["assert", "else", "if", "then"];

const NIX_CONST: &[&str] = &["false", "null", "true"];

const DOCKER_KW: &[&str] = &[
    "ADD",
    "ARG",
    "CMD",
    "COPY",
    "ENTRYPOINT",
    "ENV",
    "EXPOSE",
    "FROM",
    "HEALTHCHECK",
    "LABEL",
    "MAINTAINER",
    "ONBUILD",
    "RUN",
    "SHELL",
    "STOPSIGNAL",
    "USER",
    "VOLUME",
    "WORKDIR",
];

const DOCKER_CF: &[&str] = &["AS"];

const MAKE_KW: &[&str] = &[
    "define", "endef", "export", "include", "override", "private", "sinclude", "undefine",
    "unexport", "vpath",
];

const MAKE_CF: &[&str] = &["else", "endif", "ifdef", "ifeq", "ifndef", "ifneq"];

const CMAKE_KW: &[&str] = &[
    "add_custom_command",
    "add_custom_target",
    "add_definitions",
    "add_executable",
    "add_library",
    "add_subdirectory",
    "cmake_minimum_required",
    "configure_file",
    "file",
    "find_package",
    "function",
    "include",
    "include_directories",
    "install",
    "list",
    "macro",
    "message",
    "option",
    "project",
    "set",
    "set_target_properties",
    "string",
    "target_compile_definitions",
    "target_compile_options",
    "target_include_directories",
    "target_link_libraries",
];

const CMAKE_CF: &[&str] = &[
    "break",
    "continue",
    "else",
    "elseif",
    "endforeach",
    "endfunction",
    "endif",
    "endmacro",
    "endwhile",
    "foreach",
    "if",
    "return",
    "while",
];

const CMAKE_CONST: &[&str] = &[
    "FALSE",
    "INTERFACE",
    "OFF",
    "ON",
    "PRIVATE",
    "PUBLIC",
    "SHARED",
    "STATIC",
    "TRUE",
];

const TOML_CONST: &[&str] = &["false", "inf", "nan", "true"];

const YAML_CONST: &[&str] = &["false", "no", "null", "off", "on", "true", "yes", "~"];

const SQL_KW: &[&str] = &[
    "add",
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "column",
    "constraint",
    "create",
    "cross",
    "database",
    "default",
    "delete",
    "desc",
    "distinct",
    "drop",
    "exists",
    "foreign",
    "from",
    "full",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "key",
    "left",
    "like",
    "limit",
    "not",
    "offset",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "references",
    "right",
    "select",
    "set",
    "table",
    "union",
    "unique",
    "update",
    "values",
    "view",
    "where",
    "with",
];

const SQL_CF: &[&str] = &[
    "begin", "case", "commit", "else", "end", "if", "rollback", "then", "when",
];

const SQL_TY: &[&str] = &[
    "bigint",
    "blob",
    "boolean",
    "char",
    "date",
    "decimal",
    "double",
    "float",
    "int",
    "integer",
    "json",
    "jsonb",
    "numeric",
    "real",
    "serial",
    "smallint",
    "text",
    "timestamp",
    "uuid",
    "varchar",
];

const SQL_CONST: &[&str] = &["false", "null", "true"];

const LUA_KW: &[&str] = &["and", "end", "function", "in", "local", "not", "or"];

const LUA_CF: &[&str] = &[
    "break", "do", "else", "elseif", "for", "goto", "if", "repeat", "return", "then", "until",
    "while",
];

const LUA_CONST: &[&str] = &["false", "nil", "true"];

const HASKELL_KW: &[&str] = &[
    "class",
    "data",
    "default",
    "deriving",
    "family",
    "foreign",
    "import",
    "in",
    "infix",
    "infixl",
    "infixr",
    "instance",
    "let",
    "module",
    "newtype",
    "qualified",
    "type",
    "where",
];

const HASKELL_CF: &[&str] = &["case", "do", "else", "if", "of", "then"];

const HASKELL_TY: &[&str] = &[
    "Bool", "Char", "Double", "Either", "Float", "IO", "Int", "Integer", "Maybe", "String",
];

const HASKELL_CONST: &[&str] = &["False", "Just", "Left", "Nothing", "Right", "True"];

const ASM_KW: &[&str] = &[
    "add", "and", "call", "cmp", "dec", "div", "imul", "inc", "lea", "mov", "movzx", "mul", "neg",
    "nop", "not", "or", "pop", "push", "sar", "section", "shl", "shr", "sub", "syscall", "test",
    "xor",
];

const ASM_CF: &[&str] = &[
    "ja", "jae", "jb", "jbe", "je", "jg", "jge", "jl", "jle", "jmp", "jne", "jnz", "jz", "loop",
    "ret",
];

const ASM_TY: &[&str] = &[
    "byte", "db", "dd", "dq", "dw", "dword", "global", "qword", "word",
];

const ASM_CONST: &[&str] = &[
    "eax", "ebp", "ebx", "ecx", "edi", "edx", "esi", "esp", "r10", "r11", "r12", "r13", "r14",
    "r15", "r8", "r9", "rax", "rbp", "rbx", "rcx", "rdi", "rdx", "rip", "rsi", "rsp",
];

const SPIRV_KW: &[&str] = &[
    "OpAccessChain",
    "OpBranch",
    "OpBranchConditional",
    "OpCapability",
    "OpCompositeConstruct",
    "OpCompositeExtract",
    "OpConstant",
    "OpDecorate",
    "OpEntryPoint",
    "OpExecutionMode",
    "OpExtInst",
    "OpExtInstImport",
    "OpFAdd",
    "OpFMul",
    "OpFunction",
    "OpFunctionEnd",
    "OpFunctionParameter",
    "OpIAdd",
    "OpLabel",
    "OpLoad",
    "OpMemoryModel",
    "OpName",
    "OpReturn",
    "OpReturnValue",
    "OpSampledImage",
    "OpStore",
    "OpTypeArray",
    "OpTypeBool",
    "OpTypeFloat",
    "OpTypeFunction",
    "OpTypeImage",
    "OpTypeInt",
    "OpTypeMatrix",
    "OpTypePointer",
    "OpTypeSampledImage",
    "OpTypeStruct",
    "OpTypeVector",
    "OpTypeVoid",
    "OpVariable",
];

const SPIRV_CONST: &[&str] = &[
    "Binding",
    "Block",
    "BuiltIn",
    "DescriptorSet",
    "Fragment",
    "Function",
    "GLCompute",
    "GLSL450",
    "Input",
    "Location",
    "Logical",
    "Output",
    "Position",
    "PushConstant",
    "Shader",
    "StorageBuffer",
    "Uniform",
    "UniformConstant",
    "Vertex",
];

const BATCH_KW: &[&str] = &[
    "call", "cd", "cls", "copy", "del", "dir", "echo", "endlocal", "md", "mkdir", "move", "off",
    "on", "pause", "popd", "pushd", "rd", "ren", "rmdir", "set", "setlocal", "shift", "start",
    "title", "type",
];

const BATCH_CF: &[&str] = &[
    "do",
    "else",
    "errorlevel",
    "exist",
    "exit",
    "for",
    "goto",
    "if",
    "in",
    "not",
];

const PROTO_KW: &[&str] = &[
    "edition",
    "enum",
    "extend",
    "extensions",
    "import",
    "map",
    "message",
    "oneof",
    "option",
    "optional",
    "package",
    "public",
    "repeated",
    "required",
    "reserved",
    "returns",
    "rpc",
    "service",
    "stream",
    "syntax",
    "to",
    "weak",
];

const PROTO_TY: &[&str] = &[
    "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
    "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
];

const PROTO_CONST: &[&str] = &["false", "true"];

const GRAPHQL_KW: &[&str] = &[
    "directive",
    "enum",
    "extend",
    "fragment",
    "implements",
    "input",
    "interface",
    "mutation",
    "on",
    "query",
    "repeatable",
    "scalar",
    "schema",
    "subscription",
    "type",
    "union",
];

const GRAPHQL_TY: &[&str] = &["Boolean", "Float", "ID", "Int", "String"];

const GRAPHQL_CONST: &[&str] = &["false", "null", "true"];

const SPEC_RUST: LanguageSpec = LanguageSpec {
    keywords: RUST_KW,
    control_flow: RUST_CF,
    types: RUST_TY,
    constants: RUST_CONST,
    nested_block_comments: true,
    rust_raw_strings: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_C: LanguageSpec = LanguageSpec {
    keywords: C_KW,
    control_flow: C_CF,
    types: C_TY,
    constants: C_CONST,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_CPP: LanguageSpec = LanguageSpec {
    keywords: CPP_KW,
    control_flow: CPP_CF,
    types: CPP_TY,
    constants: CPP_CONST,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_CSHARP: LanguageSpec = LanguageSpec {
    keywords: CSHARP_KW,
    control_flow: CSHARP_CF,
    types: CSHARP_TY,
    constants: CSHARP_CONST,
    triple_quotes: true,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_GO: LanguageSpec = LanguageSpec {
    keywords: GO_KW,
    control_flow: GO_CF,
    types: GO_TY,
    constants: GO_CONST,
    backtick_strings: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_JAVA: LanguageSpec = LanguageSpec {
    keywords: JAVA_KW,
    control_flow: JAVA_CF,
    types: JAVA_TY,
    constants: JAVA_CONST,
    triple_quotes: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_KOTLIN: LanguageSpec = LanguageSpec {
    keywords: KOTLIN_KW,
    control_flow: KOTLIN_CF,
    types: KOTLIN_TY,
    constants: KOTLIN_CONST,
    nested_block_comments: true,
    triple_quotes: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_SWIFT: LanguageSpec = LanguageSpec {
    keywords: SWIFT_KW,
    control_flow: SWIFT_CF,
    types: SWIFT_TY,
    constants: SWIFT_CONST,
    nested_block_comments: true,
    triple_quotes: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_ZIG: LanguageSpec = LanguageSpec {
    keywords: ZIG_KW,
    control_flow: ZIG_CF,
    types: ZIG_TY,
    constants: ZIG_CONST,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_JS: LanguageSpec = LanguageSpec {
    keywords: JS_KW,
    control_flow: JS_CF,
    types: JS_TY,
    constants: JS_CONST,
    backtick_strings: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_TS: LanguageSpec = LanguageSpec {
    keywords: TS_KW,
    control_flow: JS_CF,
    types: TS_TY,
    constants: JS_CONST,
    backtick_strings: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_DART: LanguageSpec = LanguageSpec {
    keywords: DART_KW,
    control_flow: DART_CF,
    types: DART_TY,
    constants: DART_CONST,
    triple_quotes: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_SCALA: LanguageSpec = LanguageSpec {
    keywords: SCALA_KW,
    control_flow: SCALA_CF,
    types: SCALA_TY,
    constants: SCALA_CONST,
    nested_block_comments: true,
    triple_quotes: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_OBJC: LanguageSpec = LanguageSpec {
    keywords: OBJC_KW,
    control_flow: C_CF,
    types: OBJC_TY,
    constants: OBJC_CONST,
    hash_preprocessor: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_PHP: LanguageSpec = LanguageSpec {
    keywords: PHP_KW,
    control_flow: PHP_CF,
    types: PHP_TY,
    constants: PHP_CONST,
    dollar_vars: true,
    slash_comments: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_HLSL: LanguageSpec = LanguageSpec {
    keywords: HLSL_KW,
    control_flow: C_CF,
    types: HLSL_TY,
    constants: HLSL_CONST,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_GLSL: LanguageSpec = LanguageSpec {
    keywords: GLSL_KW,
    control_flow: GLSL_CF,
    types: GLSL_TY,
    constants: GLSL_CONST,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_WGSL: LanguageSpec = LanguageSpec {
    keywords: WGSL_KW,
    control_flow: WGSL_CF,
    types: WGSL_TY,
    constants: WGSL_CONST,
    nested_block_comments: true,
    at_attributes: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_MSL: LanguageSpec = LanguageSpec {
    keywords: MSL_KW,
    control_flow: C_CF,
    types: MSL_TY,
    constants: MSL_CONST,
    hash_preprocessor: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_PYTHON: LanguageSpec = LanguageSpec {
    keywords: PY_KW,
    control_flow: PY_CF,
    types: PY_TY,
    constants: PY_CONST,
    triple_quotes: true,
    at_attributes: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_SHELL: LanguageSpec = LanguageSpec {
    keywords: SH_KW,
    control_flow: SH_CF,
    constants: SH_CONST,
    backtick_strings: true,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_POWERSHELL: LanguageSpec = LanguageSpec {
    keywords: PS_KW,
    control_flow: PS_CF,
    types: PS_TY,
    constants: PS_CONST,
    case_insensitive: true,
    dollar_vars: true,
    hash_comments: true,
    powershell_block_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_RUBY: LanguageSpec = LanguageSpec {
    keywords: RUBY_KW,
    control_flow: RUBY_CF,
    types: RUBY_TY,
    constants: RUBY_CONST,
    at_attributes: true,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_PERL: LanguageSpec = LanguageSpec {
    keywords: PERL_KW,
    control_flow: PERL_CF,
    constants: PERL_CONST,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_ELIXIR: LanguageSpec = LanguageSpec {
    keywords: ELIXIR_KW,
    control_flow: ELIXIR_CF,
    constants: ELIXIR_CONST,
    triple_quotes: true,
    at_attributes: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_R: LanguageSpec = LanguageSpec {
    keywords: R_KW,
    control_flow: R_CF,
    types: R_TY,
    constants: R_CONST,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_NIX: LanguageSpec = LanguageSpec {
    keywords: NIX_KW,
    control_flow: NIX_CF,
    constants: NIX_CONST,
    slash_comments: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_DOCKERFILE: LanguageSpec = LanguageSpec {
    keywords: DOCKER_KW,
    control_flow: DOCKER_CF,
    case_insensitive: true,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_MAKEFILE: LanguageSpec = LanguageSpec {
    keywords: MAKE_KW,
    control_flow: MAKE_CF,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_CMAKE: LanguageSpec = LanguageSpec {
    keywords: CMAKE_KW,
    control_flow: CMAKE_CF,
    constants: CMAKE_CONST,
    case_insensitive: true,
    dollar_vars: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_TOML: LanguageSpec = LanguageSpec {
    constants: TOML_CONST,
    triple_quotes: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_YAML: LanguageSpec = LanguageSpec {
    constants: YAML_CONST,
    case_insensitive: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_SQL: LanguageSpec = LanguageSpec {
    keywords: SQL_KW,
    control_flow: SQL_CF,
    types: SQL_TY,
    constants: SQL_CONST,
    case_insensitive: true,
    dash_comments: true,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_LUA: LanguageSpec = LanguageSpec {
    keywords: LUA_KW,
    control_flow: LUA_CF,
    constants: LUA_CONST,
    dash_comments: true,
    lua_long_brackets: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_HASKELL: LanguageSpec = LanguageSpec {
    keywords: HASKELL_KW,
    control_flow: HASKELL_CF,
    types: HASKELL_TY,
    constants: HASKELL_CONST,
    nested_block_comments: true,
    dash_comments: true,
    haskell_block_comments: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_ASSEMBLY: LanguageSpec = LanguageSpec {
    keywords: ASM_KW,
    control_flow: ASM_CF,
    types: ASM_TY,
    constants: ASM_CONST,
    case_insensitive: true,
    semi_comments: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_SPIRV: LanguageSpec = LanguageSpec {
    keywords: SPIRV_KW,
    constants: SPIRV_CONST,
    semi_comments: true,
    spirv_ssa: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_BATCH: LanguageSpec = LanguageSpec {
    keywords: BATCH_KW,
    control_flow: BATCH_CF,
    case_insensitive: true,
    batch_comments: true,
    ..LanguageSpec::base(LexerFamily::DashSemi)
};
const SPEC_HTML: LanguageSpec = LanguageSpec::base(LexerFamily::Markup);
const SPEC_XML: LanguageSpec = LanguageSpec::base(LexerFamily::Markup);
const SPEC_CSS: LanguageSpec = LanguageSpec {
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::Css)
};
const SPEC_LATEX: LanguageSpec = LanguageSpec::base(LexerFamily::LaTeX);
const SPEC_MARKDOWN: LanguageSpec = LanguageSpec::base(LexerFamily::Markdown);
const SPEC_JSON: LanguageSpec = LanguageSpec {
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::Json)
};
const SPEC_INI: LanguageSpec = LanguageSpec::base(LexerFamily::Ini);
const SPEC_PROTO: LanguageSpec = LanguageSpec {
    keywords: PROTO_KW,
    types: PROTO_TY,
    constants: PROTO_CONST,
    slash_comments: true,
    ..LanguageSpec::base(LexerFamily::CFamily)
};
const SPEC_GRAPHQL: LanguageSpec = LanguageSpec {
    keywords: GRAPHQL_KW,
    types: GRAPHQL_TY,
    constants: GRAPHQL_CONST,
    triple_quotes: true,
    at_attributes: true,
    hash_comments: true,
    ..LanguageSpec::base(LexerFamily::HashScript)
};
const SPEC_DIFF: LanguageSpec = LanguageSpec::base(LexerFamily::Diff);
const SPEC_LOG: LanguageSpec = LanguageSpec::base(LexerFamily::Log);
const SPEC_CSV: LanguageSpec = LanguageSpec::base(LexerFamily::Csv);
const SPEC_HEX: LanguageSpec = LanguageSpec::base(LexerFamily::Hex);
const SPEC_PLAIN: LanguageSpec = LanguageSpec::base(LexerFamily::PlainText);

/// 按 [`SyntaxLanguage`] 返回对应的静态词法规范。
#[must_use]
pub(crate) const fn spec_for(lang: SyntaxLanguage) -> &'static LanguageSpec {
    match lang {
        SyntaxLanguage::Rust => &SPEC_RUST,
        SyntaxLanguage::C => &SPEC_C,
        SyntaxLanguage::Cpp => &SPEC_CPP,
        SyntaxLanguage::CSharp => &SPEC_CSHARP,
        SyntaxLanguage::Go => &SPEC_GO,
        SyntaxLanguage::Java => &SPEC_JAVA,
        SyntaxLanguage::Kotlin => &SPEC_KOTLIN,
        SyntaxLanguage::Swift => &SPEC_SWIFT,
        SyntaxLanguage::Zig => &SPEC_ZIG,
        SyntaxLanguage::JavaScript => &SPEC_JS,
        SyntaxLanguage::TypeScript => &SPEC_TS,
        SyntaxLanguage::Dart => &SPEC_DART,
        SyntaxLanguage::Scala => &SPEC_SCALA,
        SyntaxLanguage::ObjC => &SPEC_OBJC,
        SyntaxLanguage::Php => &SPEC_PHP,
        SyntaxLanguage::Hlsl => &SPEC_HLSL,
        SyntaxLanguage::Glsl => &SPEC_GLSL,
        SyntaxLanguage::Wgsl => &SPEC_WGSL,
        SyntaxLanguage::Msl => &SPEC_MSL,
        SyntaxLanguage::Python => &SPEC_PYTHON,
        SyntaxLanguage::Shell => &SPEC_SHELL,
        SyntaxLanguage::PowerShell => &SPEC_POWERSHELL,
        SyntaxLanguage::Ruby => &SPEC_RUBY,
        SyntaxLanguage::Perl => &SPEC_PERL,
        SyntaxLanguage::Elixir => &SPEC_ELIXIR,
        SyntaxLanguage::R => &SPEC_R,
        SyntaxLanguage::Nix => &SPEC_NIX,
        SyntaxLanguage::Dockerfile => &SPEC_DOCKERFILE,
        SyntaxLanguage::Makefile => &SPEC_MAKEFILE,
        SyntaxLanguage::CMake => &SPEC_CMAKE,
        SyntaxLanguage::Toml => &SPEC_TOML,
        SyntaxLanguage::Yaml => &SPEC_YAML,
        SyntaxLanguage::Sql => &SPEC_SQL,
        SyntaxLanguage::Lua => &SPEC_LUA,
        SyntaxLanguage::Haskell => &SPEC_HASKELL,
        SyntaxLanguage::Assembly => &SPEC_ASSEMBLY,
        SyntaxLanguage::SpirvAsm => &SPEC_SPIRV,
        SyntaxLanguage::Batch => &SPEC_BATCH,
        SyntaxLanguage::Html => &SPEC_HTML,
        SyntaxLanguage::Xml => &SPEC_XML,
        SyntaxLanguage::Css => &SPEC_CSS,
        SyntaxLanguage::LaTeX => &SPEC_LATEX,
        SyntaxLanguage::Markdown => &SPEC_MARKDOWN,
        SyntaxLanguage::Json => &SPEC_JSON,
        SyntaxLanguage::Ini => &SPEC_INI,
        SyntaxLanguage::Proto => &SPEC_PROTO,
        SyntaxLanguage::GraphQl => &SPEC_GRAPHQL,
        SyntaxLanguage::Diff => &SPEC_DIFF,
        SyntaxLanguage::Log => &SPEC_LOG,
        SyntaxLanguage::Csv => &SPEC_CSV,
        SyntaxLanguage::Hex => &SPEC_HEX,
        SyntaxLanguage::PlainText => &SPEC_PLAIN,
    }
}

/// 在严格字典序静态表中执行二分查找；当 `case_insensitive` 为 `true` 时支持栈上 ASCII 小写归一（零堆分配）。
#[must_use]
pub(crate) fn table_contains(table: &[&str], word: &str, case_insensitive: bool) -> bool {
    if table.is_empty() {
        return false;
    }
    if !case_insensitive {
        return table.binary_search(&word).is_ok();
    }
    if table.binary_search(&word).is_ok() {
        return true;
    }
    if word.len() > 64 {
        return false;
    }
    let mut lower = [0u8; 64];
    for (dst, &b) in lower.iter_mut().zip(word.as_bytes()) {
        *dst = b.to_ascii_lowercase();
    }
    if let Ok(s) = core::str::from_utf8(&lower[..word.len()]) {
        if table.binary_search(&s).is_ok() {
            return true;
        }
    }
    let mut upper = [0u8; 64];
    for (dst, &b) in upper.iter_mut().zip(word.as_bytes()) {
        *dst = b.to_ascii_uppercase();
    }
    if let Ok(s) = core::str::from_utf8(&upper[..word.len()]) {
        return table.binary_search(&s).is_ok();
    }
    false
}
