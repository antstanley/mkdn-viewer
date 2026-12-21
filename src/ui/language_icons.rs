//! Language icons from [vscode-icons](https://github.com/vscode-icons/vscode-icons)
//! (CC BY-SA 4.0; see `assets/file-icons/LICENSE.md`) for every extension the source
//! viewer syntax-highlights.
//!
//! The extensions come from the `two-face` syntax set used by `crate::highlight`; the
//! icon for each follows the vscode-icons file list. Light-theme variants are used with
//! the Paper theme where vscode-icons provides one.
use gpui::{Image, ImageFormat};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

macro_rules! svg {
    ($file:literal) => {
        include_bytes!(concat!("../../assets/file-icons/vscode-icons/", $file))
    };
}

const ACTIONSCRIPT: &[u8] = svg!("file_type_actionscript.svg");
const ADA: &[u8] = svg!("file_type_ada.svg");
const APACHE: &[u8] = svg!("file_type_apache.svg");
const APPLESCRIPT: &[u8] = svg!("file_type_applescript.svg");
const ASCIIDOC: &[u8] = svg!("file_type_asciidoc.svg");
const ASP: &[u8] = svg!("file_type_asp.svg");
const ASSEMBLY: &[u8] = svg!("file_type_assembly.svg");
const AWK: &[u8] = svg!("file_type_awk.svg");
const BAT: &[u8] = svg!("file_type_bat.svg");
const C: &[u8] = svg!("file_type_c.svg");
const CABAL: &[u8] = svg!("file_type_cabal.svg");
const CFM: &[u8] = svg!("file_type_cfm.svg");
const CHEADER: &[u8] = svg!("file_type_cheader.svg");
const CLOJURE: &[u8] = svg!("file_type_clojure.svg");
const CLOJURESCRIPT: &[u8] = svg!("file_type_clojurescript.svg");
const CMAKE: &[u8] = svg!("file_type_cmake.svg");
const COBOL: &[u8] = svg!("file_type_cobol.svg");
const COFFEESCRIPT: &[u8] = svg!("file_type_coffeescript.svg");
const CONFIG: &[u8] = svg!("file_type_config.svg");
const CONFIG_LIGHT: &[u8] = svg!("file_type_light_config.svg");
const CPP: &[u8] = svg!("file_type_cpp.svg");
const CPPHEADER: &[u8] = svg!("file_type_cppheader.svg");
const CRYSTAL: &[u8] = svg!("file_type_crystal.svg");
const CSHARP: &[u8] = svg!("file_type_csharp.svg");
const CSS: &[u8] = svg!("file_type_css.svg");
const CUE: &[u8] = svg!("file_type_cue.svg");
const DARTLANG: &[u8] = svg!("file_type_dartlang.svg");
const DELPHI: &[u8] = svg!("file_type_delphi.svg");
const DIFF: &[u8] = svg!("file_type_diff.svg");
const DLANG: &[u8] = svg!("file_type_dlang.svg");
const DOCKER: &[u8] = svg!("file_type_docker.svg");
const DOTENV: &[u8] = svg!("file_type_dotenv.svg");
const ELIXIR: &[u8] = svg!("file_type_elixir.svg");
const ELM: &[u8] = svg!("file_type_elm.svg");
const EMACS: &[u8] = svg!("file_type_emacs.svg");
const ERB: &[u8] = svg!("file_type_erb.svg");
const ERLANG: &[u8] = svg!("file_type_erlang.svg");
const FORTRAN: &[u8] = svg!("file_type_fortran.svg");
const FSHARP: &[u8] = svg!("file_type_fsharp.svg");
const GIT: &[u8] = svg!("file_type_git.svg");
const GLSL: &[u8] = svg!("file_type_glsl.svg");
const GNUPLOT: &[u8] = svg!("file_type_gnuplot.svg");
const GO: &[u8] = svg!("file_type_go.svg");
const GODOT: &[u8] = svg!("file_type_godot.svg");
const GRADLE: &[u8] = svg!("file_type_gradle.svg");
const GRADLE_LIGHT: &[u8] = svg!("file_type_light_gradle.svg");
const GRAPHQL: &[u8] = svg!("file_type_graphql.svg");
const GRAPHVIZ: &[u8] = svg!("file_type_graphviz.svg");
const GROOVY: &[u8] = svg!("file_type_groovy.svg");
const HAML: &[u8] = svg!("file_type_haml.svg");
const HASKELL: &[u8] = svg!("file_type_haskell.svg");
const HTML: &[u8] = svg!("file_type_html.svg");
const HTTP: &[u8] = svg!("file_type_http.svg");
const IDRIS: &[u8] = svg!("file_type_idris.svg");
const INC: &[u8] = svg!("file_type_inc.svg");
const INI: &[u8] = svg!("file_type_ini.svg");
const JAVA: &[u8] = svg!("file_type_java.svg");
const JBUILDER: &[u8] = svg!("file_type_jbuilder.svg");
const JINJA: &[u8] = svg!("file_type_jinja.svg");
const JS: &[u8] = svg!("file_type_js.svg");
const JSON: &[u8] = svg!("file_type_json.svg");
const JSON_LIGHT: &[u8] = svg!("file_type_light_json.svg");
const JSONNET: &[u8] = svg!("file_type_jsonnet.svg");
const JSP: &[u8] = svg!("file_type_jsp.svg");
const JULIA: &[u8] = svg!("file_type_julia.svg");
const JUPYTER: &[u8] = svg!("file_type_jupyter.svg");
const KEY: &[u8] = svg!("file_type_key.svg");
const KOTLIN: &[u8] = svg!("file_type_kotlin.svg");
const LEAN: &[u8] = svg!("file_type_lean.svg");
const LESS: &[u8] = svg!("file_type_less.svg");
const LISP: &[u8] = svg!("file_type_lisp.svg");
const LIVESCRIPT: &[u8] = svg!("file_type_livescript.svg");
const LOG: &[u8] = svg!("file_type_log.svg");
const LUA: &[u8] = svg!("file_type_lua.svg");
const MANIFEST: &[u8] = svg!("file_type_manifest.svg");
const MATLAB: &[u8] = svg!("file_type_matlab.svg");
const MEDIAWIKI: &[u8] = svg!("file_type_mediawiki.svg");
const NGINX: &[u8] = svg!("file_type_nginx.svg");
const NIM: &[u8] = svg!("file_type_nim.svg");
const NINJA: &[u8] = svg!("file_type_ninja.svg");
const NIX: &[u8] = svg!("file_type_nix.svg");
const NSI: &[u8] = svg!("file_type_nsi.svg");
const OBJECTIVEC: &[u8] = svg!("file_type_objectivec.svg");
const OBJECTIVECPP: &[u8] = svg!("file_type_objectivecpp.svg");
const OCAML: &[u8] = svg!("file_type_ocaml.svg");
const OCAML_INTF: &[u8] = svg!("file_type_ocaml_intf.svg");
const ORG: &[u8] = svg!("file_type_org.svg");
const PATCH: &[u8] = svg!("file_type_patch.svg");
const PERL: &[u8] = svg!("file_type_perl.svg");
const PHP: &[u8] = svg!("file_type_php.svg");
const PIP: &[u8] = svg!("file_type_pip.svg");
const PROTOBUF: &[u8] = svg!("file_type_protobuf.svg");
const PUPPET: &[u8] = svg!("file_type_puppet.svg");
const PURESCRIPT: &[u8] = svg!("file_type_purescript.svg");
const PYTHON: &[u8] = svg!("file_type_python.svg");
const QML: &[u8] = svg!("file_type_qml.svg");
const R: &[u8] = svg!("file_type_r.svg");
const RACKET: &[u8] = svg!("file_type_racket.svg");
const RAILS: &[u8] = svg!("file_type_rails.svg");
const RAKE: &[u8] = svg!("file_type_rake.svg");
const REACTTS: &[u8] = svg!("file_type_reactts.svg");
const REGISTRY: &[u8] = svg!("file_type_registry.svg");
const REGO: &[u8] = svg!("file_type_rego.svg");
const REST: &[u8] = svg!("file_type_rest.svg");
const ROBOTFRAMEWORK: &[u8] = svg!("file_type_robotframework.svg");
const RSS: &[u8] = svg!("file_type_rss.svg");
const RUBY: &[u8] = svg!("file_type_ruby.svg");
const RUBYGEMS: &[u8] = svg!("file_type_rubygems.svg");
const RUST: &[u8] = svg!("file_type_rust.svg");
const SASS: &[u8] = svg!("file_type_sass.svg");
const SCALA: &[u8] = svg!("file_type_scala.svg");
const SCSS: &[u8] = svg!("file_type_scss.svg");
const SHELL: &[u8] = svg!("file_type_shell.svg");
const SLIM: &[u8] = svg!("file_type_slim.svg");
const SOLIDITY: &[u8] = svg!("file_type_solidity.svg");
const SQL: &[u8] = svg!("file_type_sql.svg");
const STYLUS: &[u8] = svg!("file_type_stylus.svg");
const SUBLIME: &[u8] = svg!("file_type_sublime.svg");
const SVELTE: &[u8] = svg!("file_type_svelte.svg");
const SWIFT: &[u8] = svg!("file_type_swift.svg");
const SYSTEMVERILOG: &[u8] = svg!("file_type_systemverilog.svg");
const TCL: &[u8] = svg!("file_type_tcl.svg");
const TERRAFORM: &[u8] = svg!("file_type_terraform.svg");
const TEX: &[u8] = svg!("file_type_tex.svg");
const TEX_LIGHT: &[u8] = svg!("file_type_light_tex.svg");
const TEXTILE: &[u8] = svg!("file_type_textile.svg");
const TOML: &[u8] = svg!("file_type_toml.svg");
const TWIG: &[u8] = svg!("file_type_twig.svg");
const TYPESCRIPT: &[u8] = svg!("file_type_typescript.svg");
const VHDL: &[u8] = svg!("file_type_vhdl.svg");
const VIM: &[u8] = svg!("file_type_vim.svg");
const VUE: &[u8] = svg!("file_type_vue.svg");
const VYPER: &[u8] = svg!("file_type_vyper.svg");
const WGSL: &[u8] = svg!("file_type_wgsl.svg");
const XAML: &[u8] = svg!("file_type_xaml.svg");
const XML: &[u8] = svg!("file_type_xml.svg");
const YAML: &[u8] = svg!("file_type_yaml.svg");
const ZIG: &[u8] = svg!("file_type_zig.svg");

/// The SVG for a lowercase extension, preferring the light variant when `light`.
fn icon_bytes(ext: &str, light: bool) -> Option<&'static [u8]> {
    let (dark, light_variant): (&[u8], Option<&[u8]>) = match ext {
        "as" => (ACTIONSCRIPT, None),
        "adb" | "ads" | "gpr" => (ADA, None),
        "envvars" | "htaccess" | "htgroups" | "htpasswd" => (APACHE, None),
        "applescript" | "editor" | "script" => (APPLESCRIPT, None),
        "ad" | "adoc" | "asciidoc" => (ASCIIDOC, None),
        "asa" | "asp" => (ASP, None),
        "asm" | "mac" | "nasm" | "yasm" => (ASSEMBLY, None),
        "awk" => (AWK, None),
        "bat" | "cmd" => (BAT, None),
        "c" => (C, None),
        "cabal" => (CABAL, None),
        "cfc" | "cfm" | "cfml" => (CFM, None),
        "h" => (CHEADER, None),
        "clj" | "cljc" | "edn" => (CLOJURE, None),
        "cljs" => (CLOJURESCRIPT, None),
        "cmake" => (CMAKE, None),
        "cbl" | "ccp" | "cob" | "dds" | "pco" | "scbl" | "wks" => (COBOL, None),
        "coffee" | "cson" => (COFFEESCRIPT, None),
        "properties" | "ssh_config" | "sshd_config" => (CONFIG, Some(CONFIG_LIGHT)),
        "c++" | "cc" | "cp" | "cpp" | "cxx" | "inl" | "ipp" => (CPP, None),
        "h++" | "hh" | "hpp" | "hxx" => (CPPHEADER, None),
        "cr" => (CRYSTAL, None),
        "cs" | "csx" => (CSHARP, None),
        "css" => (CSS, None),
        "cue" => (CUE, None),
        "dart" => (DARTLANG, None),
        "dpr" | "p" | "pas" => (DELPHI, None),
        "diff" => (DIFF, None),
        "d" | "di" => (DLANG, None),
        "dockerfile" => (DOCKER, None),
        "env" => (DOTENV, None),
        "ex" | "exs" => (ELIXIR, None),
        "elm" => (ELM, None),
        "el" => (EMACS, None),
        "erb" | "erbsql" | "rails" | "rhtml" => (ERB, None),
        "emakefile" | "erl" | "escript" | "hrl" | "yaws" => (ERLANG, None),
        "f" | "f03" | "f08" | "f77" | "f90" | "f95" | "for" | "fpp" => (FORTRAN, None),
        "fs" | "fsi" | "fsx" => (FSHARP, None),
        "attributes" | "exclude" | "gitattributes" | "gitconfig" | "gitignore" | "mailmap" => (GIT, None),
        "comp" | "frag" | "fsh" | "fshader" | "geom" | "glsl" | "gs" | "gsh" | "gshader" | "mesh" | "rahit" | "rcall" | "rchit" | "rgen" | "rint" | "rmiss" | "task" | "tesc" | "tese" | "vert" | "vs" | "vsh" | "vshader" => (GLSL, None),
        "gnu" | "gnuplot" | "gp" | "gpl" | "plot" | "plt" => (GNUPLOT, None),
        "go" => (GO, None),
        "gd" => (GODOT, None),
        "gradle" => (GRADLE, Some(GRADLE_LIGHT)),
        "gql" | "graphql" | "graphqls" => (GRAPHQL, None),
        "dot" | "gv" => (GRAPHVIZ, None),
        "groovy" | "gvy" => (GROOVY, None),
        "haml" => (HAML, None),
        "hs" | "lhs" => (HASKELL, None),
        "htm" | "html" | "shtml" | "xhtml" => (HTML, None),
        "http" => (HTTP, None),
        "idr" => (IDRIS, None),
        "inc" => (INC, None),
        "cfg" | "desktop" | "hgrc" | "inf" | "ini" | "lng" | "url" => (INI, None),
        "bsh" | "java" => (JAVA, None),
        "jbuilder" => (JBUILDER, None),
        "j2" | "jinja" | "jinja2" => (JINJA, None),
        "htc" | "js" => (JS, None),
        "json" | "sublime-build" | "sublime-color-scheme" | "sublime-commands" | "sublime-completions" | "sublime-keymap" | "sublime-macro" | "sublime-menu" | "sublime-mousemap" | "sublime-settings" | "sublime-theme" => (JSON, Some(JSON_LIGHT)),
        "jsonnet" | "libjsonnet" | "libsonnet" => (JSONNET, None),
        "jsp" => (JSP, None),
        "jl" => (JULIA, None),
        "ipynb" => (JUPYTER, None),
        "authorized_keys" | "authorized_keys2" | "known_hosts" | "pub" => (KEY, None),
        "kt" | "kts" => (KOTLIN, None),
        "lean" => (LEAN, None),
        "less" => (LESS, None),
        "cl" | "clisp" | "fasl" | "l" | "lisp" | "lsp" | "mud" | "scm" | "sld" | "ss" => (LISP, None),
        "ls" => (LIVESCRIPT, None),
        "log" => (LOG, None),
        "lua" => (LUA, None),
        "groff" | "man" | "troff" => (MANIFEST, None),
        "matlab" => (MATLAB, None),
        "mediawiki" | "wiki" | "wikipedia" => (MEDIAWIKI, None),
        "conf" | "fastcgi_params" | "scgi_params" | "uwsgi_params" => (NGINX, None),
        "nim" | "nimble" | "nims" => (NIM, None),
        "ninja" => (NINJA, None),
        "nix" => (NIX, None),
        "bnsh" | "bnsi" | "nsdinc" | "nsh" | "nsi" => (NSI, None),
        "m" => (OBJECTIVEC, None),
        "mm" => (OBJECTIVECPP, None),
        "ml" | "mll" | "mly" => (OCAML, None),
        "mli" => (OCAML_INTF, None),
        "org" => (ORG, None),
        "patch" => (PATCH, None),
        "pc" | "pl" | "pm" | "pmc" | "pod" | "t" => (PERL, None),
        "php" | "php3" | "php4" | "php5" | "php7" | "phps" | "phpt" | "phtml" => (PHP, None),
        "pip" => (PIP, None),
        "pbtxt" | "proto" | "protobuf" | "protodevel" | "prototxt" | "textpb" | "textproto" => (PROTOBUF, None),
        "epp" | "pp" => (PUPPET, None),
        "purs" => (PURESCRIPT, None),
        "bazel" | "bzl" | "cpy" | "gyp" | "gypi" | "pxd" | "pxi" | "py" | "py3" | "pyi" | "pyw" | "pyx" | "rpy" | "sconstruct" | "vpy" | "wscript" => (PYTHON, None),
        "qml" | "qmlproject" => (QML, None),
        "r" | "rd" => (R, None),
        "rkt" => (RACKET, None),
        "builder" | "rxml" => (RAILS, None),
        "rake" => (RAKE, None),
        "tsx" => (REACTTS, None),
        "reg" => (REGISTRY, None),
        "rego" => (REGO, None),
        "rest" | "rst" => (REST, None),
        "resource" | "robot" => (ROBOTFRAMEWORK, None),
        "rss" => (RSS, None),
        "capfile" | "cgi" | "fcgi" | "irbrc" | "podspec" | "prawn" | "rabl" | "rb" | "rbx" | "rjs" | "simplecov" | "thor" => (RUBY, None),
        "gemspec" => (RUBYGEMS, None),
        "rs" => (RUST, None),
        "sass" => (SASS, None),
        "sbt" | "sc" | "scala" => (SCALA, None),
        "scss" => (SCSS, None),
        "ash" | "bash" | "ebuild" | "eclass" | "fish" | "sh" | "zsh" => (SHELL, None),
        "skim" | "slim" => (SLIM, None),
        "sol" => (SOLIDITY, None),
        "ddl" | "dml" | "sql" => (SQL, None),
        "styl" | "stylus" => (STYLUS, None),
        "sublime-project" => (SUBLIME, None),
        "svelte" | "svlt" => (SVELTE, None),
        "swift" => (SWIFT, None),
        "sv" | "svh" | "v" | "vh" => (SYSTEMVERILOG, None),
        "adp" | "tcl" => (TCL, None),
        "hcl" | "tf" | "tfstate" | "tfvars" => (TERRAFORM, None),
        "bib" | "cls" | "ltx" | "sty" | "tex" => (TEX, Some(TEX_LIGHT)),
        "textile" => (TEXTILE, None),
        "tml" | "toml" => (TOML, None),
        "twig" => (TWIG, None),
        "cts" | "mts" | "ts" => (TYPESCRIPT, None),
        "vhd" | "vhdl" | "vho" | "vht" => (VHDL, None),
        "_exrc" | "_gvimrc" | "_vimrc" | "gvimrc" | "vim" | "vimrc" => (VIM, None),
        "vue" => (VUE, None),
        "vy" => (VYPER, None),
        "wgsl" => (WGSL, None),
        "xaml" => (XAML, None),
        "dtml" | "opml" | "rng" | "tld" | "xml" | "xsd" | "xslt" => (XML, None),
        "sublime-syntax" | "yaml" | "yml" => (YAML, None),
        "zig" | "zon" => (ZIG, None),
        _ => return None,
    };
    Some(if light { light_variant.unwrap_or(dark) } else { dark })
}

thread_local! {
    static IMAGES: RefCell<HashMap<usize, Arc<Image>>> = RefCell::new(HashMap::new());
}

/// The language icon for `ext` as a GPUI image, shared across frames so GPUI decodes
/// each icon once.
pub fn language_icon(ext: &str, light: bool) -> Option<Arc<Image>> {
    let bytes = icon_bytes(&ext.to_ascii_lowercase(), light)?;
    Some(IMAGES.with(|images| {
        images
            .borrow_mut()
            .entry(bytes.as_ptr() as usize)
            .or_insert_with(|| Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec())))
            .clone()
    }))
}

/// Every extension with a language icon.
#[cfg(test)]
pub const EXTENSIONS: &[&str] = &[
    "_exrc", "_gvimrc", "_vimrc", "ad", "adb", "adoc", "adp", "ads", "applescript", "as",
    "asa", "asciidoc", "ash", "asm", "asp", "attributes", "authorized_keys",
    "authorized_keys2", "awk", "bash", "bat", "bazel", "bib", "bnsh", "bnsi", "bsh", "builder",
    "bzl", "c", "c++", "cabal", "capfile", "cbl", "cc", "ccp", "cfc", "cfg", "cfm", "cfml",
    "cgi", "cl", "clisp", "clj", "cljc", "cljs", "cls", "cmake", "cmd", "cob", "coffee",
    "comp", "conf", "cp", "cpp", "cpy", "cr", "cs", "cson", "css", "csx", "cts", "cue", "cxx",
    "d", "dart", "ddl", "dds", "desktop", "di", "diff", "dml", "dockerfile", "dot", "dpr",
    "dtml", "ebuild", "eclass", "editor", "edn", "el", "elm", "emakefile", "env", "envvars",
    "epp", "erb", "erbsql", "erl", "escript", "ex", "exclude", "exs", "f", "f03", "f08", "f77",
    "f90", "f95", "fasl", "fastcgi_params", "fcgi", "fish", "for", "fpp", "frag", "fs", "fsh",
    "fshader", "fsi", "fsx", "gd", "gemspec", "geom", "gitattributes", "gitconfig",
    "gitignore", "glsl", "gnu", "gnuplot", "go", "gp", "gpl", "gpr", "gql", "gradle",
    "graphql", "graphqls", "groff", "groovy", "gs", "gsh", "gshader", "gv", "gvimrc", "gvy",
    "gyp", "gypi", "h", "h++", "haml", "hcl", "hgrc", "hh", "hpp", "hrl", "hs", "htaccess",
    "htc", "htgroups", "htm", "html", "htpasswd", "http", "hxx", "idr", "inc", "inf", "ini",
    "inl", "ipp", "ipynb", "irbrc", "j2", "java", "jbuilder", "jinja", "jinja2", "jl", "js",
    "json", "jsonnet", "jsp", "known_hosts", "kt", "kts", "l", "lean", "less", "lhs",
    "libjsonnet", "libsonnet", "lisp", "lng", "log", "ls", "lsp", "ltx", "lua", "m", "mac",
    "mailmap", "man", "matlab", "mediawiki", "mesh", "ml", "mli", "mll", "mly", "mm", "mts",
    "mud", "nasm", "nim", "nimble", "nims", "ninja", "nix", "nsdinc", "nsh", "nsi", "opml",
    "org", "p", "pas", "patch", "pbtxt", "pc", "pco", "php", "php3", "php4", "php5", "php7",
    "phps", "phpt", "phtml", "pip", "pl", "plot", "plt", "pm", "pmc", "pod", "podspec", "pp",
    "prawn", "properties", "proto", "protobuf", "protodevel", "prototxt", "pub", "purs", "pxd",
    "pxi", "py", "py3", "pyi", "pyw", "pyx", "qml", "qmlproject", "r", "rabl", "rahit",
    "rails", "rake", "rb", "rbx", "rcall", "rchit", "rd", "reg", "rego", "resource", "rest",
    "rgen", "rhtml", "rint", "rjs", "rkt", "rmiss", "rng", "robot", "rpy", "rs", "rss", "rst",
    "rxml", "sass", "sbt", "sc", "scala", "scbl", "scgi_params", "scm", "sconstruct", "script",
    "scss", "sh", "shtml", "simplecov", "skim", "sld", "slim", "sol", "sql", "ss",
    "ssh_config", "sshd_config", "sty", "styl", "stylus", "sublime-build",
    "sublime-color-scheme", "sublime-commands", "sublime-completions", "sublime-keymap",
    "sublime-macro", "sublime-menu", "sublime-mousemap", "sublime-project", "sublime-settings",
    "sublime-syntax", "sublime-theme", "sv", "svelte", "svh", "svlt", "swift", "t", "task",
    "tcl", "tesc", "tese", "tex", "textile", "textpb", "textproto", "tf", "tfstate", "tfvars",
    "thor", "tld", "tml", "toml", "troff", "ts", "tsx", "twig", "url", "uwsgi_params", "v",
    "vert", "vh", "vhd", "vhdl", "vho", "vht", "vim", "vimrc", "vpy", "vs", "vsh", "vshader",
    "vue", "vy", "wgsl", "wiki", "wikipedia", "wks", "wscript", "xaml", "xhtml", "xml", "xsd",
    "xslt", "yaml", "yasm", "yaws", "yml", "zig", "zon", "zsh",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_parses() {
        for light in [false, true] {
            for ext in EXTENSIONS {
                let bytes = icon_bytes(ext, light).unwrap();
                resvg::usvg::Tree::from_data(
                    bytes,
                    &resvg::usvg::Options::default(),
                    &resvg::usvg::Resolvers::default(),
                )
                .unwrap_or_else(|e| panic!("{ext}: {e}"));
            }
        }
    }

    #[test]
    fn highlighted_extensions_have_icons() {
        assert!(language_icon("rs", false).is_some());
        assert!(language_icon("PY", true).is_some());
        assert!(language_icon("hpp", false).is_some());
        assert!(language_icon("md", false).is_none());
        assert!(language_icon("unknownext", false).is_none());
        // Light variant differs from the dark icon where vscode-icons has one.
        assert_ne!(icon_bytes("json", true), icon_bytes("json", false));
    }
}
