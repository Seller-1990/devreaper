//! Recognition is cheap enough for the session hook. Cleanup additionally
//! requires fresh proof that the directory contains generated data only.
use crate::config::home_dir;
use crate::domain::EnvKind;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) struct Output {
    pub kind: EnvKind,
    pub project: PathBuf,
    pub marker: String,
}

pub(crate) fn is_build_output_name(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        matches!(
            n,
            "target"
                | "build"
                | ".next"
                | ".nuxt"
                | ".svelte-kit"
                | "out"
                | "bin"
                | "obj"
                | "dist"
                | ".vite"
                | ".vite-temp"
                | ".dart_tool"
                | ".build"
                | "__pycache__"
                | ".pytest_cache"
                | ".ruff_cache"
                | ".mypy_cache"
                | "Intermediates.noindex"
                | "ModuleCache.noindex"
                | "Index.noindex"
                | "Products"
                | "SourcePackages"
                | "Logs"
        ) || n.starts_with("cmake-build-")
    })
}

fn file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}
fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
fn read_small(path: &Path) -> Option<String> {
    if !file(path) {
        return None;
    }
    let mut data = String::new();
    let len = fs::File::open(path)
        .ok()?
        .take(512 * 1024 + 1)
        .read_to_string(&mut data)
        .ok()?;
    (len <= 512 * 1024).then_some(data)
}

pub(crate) fn dotnet_manifest(dir: &Path) -> Option<String> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let ext = name.rsplit_once('.')?.1;
        (matches!(ext, "csproj" | "vbproj" | "fsproj") && entry.file_type().ok()?.is_file())
            .then_some(name)
    })
}

fn vite_project(dir: &Path) -> bool {
    if !file(&dir.join("package.json")) {
        return false;
    }
    if [
        "vite.config.ts",
        "vite.config.js",
        "vite.config.mjs",
        "vite.config.mts",
        "vite.config.cjs",
        "vite.config.cts",
        "vue.config.js",
        "vue.config.cjs",
    ]
    .iter()
    .any(|f| file(&dir.join(f)))
    {
        return true;
    }
    let Some(pkg) = read_small(&dir.join("package.json"))
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return false;
    };
    ["dependencies", "devDependencies"].iter().any(|key| {
        ["vite", "@vue/cli-service", "vue"]
            .iter()
            .any(|name| pkg[*key].get(*name).is_some())
    }) || pkg["scripts"].as_object().is_some_and(|scripts| {
        scripts.values().any(|s| {
            s.as_str().is_some_and(|s| {
                s.split_whitespace()
                    .any(|w| matches!(w, "vite" | "vue-cli-service"))
            })
        })
    })
}

pub(crate) fn derived_data() -> PathBuf {
    home_dir().join("Library/Developer/Xcode/DerivedData")
}

fn xcode_output(path: &Path) -> Option<Output> {
    let root = derived_data();
    let relative = path.strip_prefix(&root).ok()?;
    let parts: Vec<_> = relative.iter().collect();
    let project = match parts.len() {
        1 if relative == Path::new("ModuleCache.noindex") => root.clone(),
        2 if matches!(
            parts[1].to_str()?,
            "Index.noindex" | "SourcePackages" | "Logs"
        ) =>
        {
            root.join(parts[0])
        }
        3 if parts[1] == "Build"
            && matches!(parts[2].to_str()?, "Intermediates.noindex" | "Products") =>
        {
            root.join(parts[0])
        }
        _ => return None,
    };
    if !directory(&root) || !directory(&project) || !directory(path.parent()?) {
        return None;
    }
    let marker = if project == root {
        "DerivedData"
    } else {
        if !file(&project.join("info.plist")) {
            return None;
        }
        "info.plist"
    };
    Some(Output {
        kind: EnvKind::XcodeBuild,
        project,
        marker: marker.into(),
    })
}

// May be used before the output exists. This is never authorization to remove it.
pub(crate) fn describe(path: &Path) -> Option<Output> {
    use EnvKind::*;
    let name = path.file_name()?.to_str()?;
    let dir = path.parent()?;
    let has = |marker: &str| file(&dir.join(marker));
    let output = |kind, marker: &str| {
        Some(Output {
            kind,
            project: dir.to_owned(),
            marker: marker.to_string(),
        })
    };
    match name {
        ".vite" | ".vite-temp"
            if dir.ends_with("node_modules") && directory(dir) && vite_project(dir.parent()?) =>
        {
            Some(Output {
                kind: ViteBuild,
                project: dir.parent()?.to_owned(),
                marker: "package.json".into(),
            })
        }
        "target" if has("Cargo.toml") => output(RustTarget, "Cargo.toml"),
        "target" if has("pom.xml") => output(JavaBuild, "pom.xml"),
        "build" if has("build.gradle") => output(JavaBuild, "build.gradle"),
        "build" if has("build.gradle.kts") => output(JavaBuild, "build.gradle.kts"),
        ".next" | ".nuxt" | ".svelte-kit" if has("package.json") => {
            output(FrontendCache, "package.json")
        }
        "build" | ".dart_tool" if has("pubspec.yaml") => output(DartBuild, "pubspec.yaml"),
        ".build" if has("Package.swift") => output(SwiftBuild, "Package.swift"),
        "dist" | ".vite" | ".vite-temp" if vite_project(dir) => output(ViteBuild, "package.json"),
        "bin" | "obj" if let Some(manifest) = dotnet_manifest(dir) => {
            output(DotnetBuild, &manifest)
        }
        "build" | "out" | "obj" if has("CMakeLists.txt") && file(&path.join("CMakeCache.txt")) => {
            output(CmakeBuild, "CMakeLists.txt")
        }
        n if n.starts_with("cmake-build-")
            && has("CMakeLists.txt")
            && file(&path.join("CMakeCache.txt")) =>
        {
            output(CmakeBuild, "CMakeLists.txt")
        }
        "build" | "out" | "obj" => {
            let makefile = ["GNUmakefile", "Makefile", "makefile"]
                .into_iter()
                .find(|m| has(m))?;
            if !contains_object(path, 3, &mut 256) {
                return None;
            }
            output(MakeBuild, makefile)
        }
        "__pycache__" | ".pytest_cache" | ".ruff_cache" | ".mypy_cache" => {
            for project in dir.ancestors().take(6) {
                if let Some(marker) = [
                    "pyproject.toml",
                    "setup.cfg",
                    "setup.py",
                    "requirements.txt",
                    "pytest.ini",
                    "tox.ini",
                    "Pipfile",
                    "ruff.toml",
                    "mypy.ini",
                ]
                .into_iter()
                .find(|m| file(&project.join(m)))
                {
                    return Some(Output {
                        kind: PythonCache,
                        project: project.to_owned(),
                        marker: marker.into(),
                    });
                }
                if project.join(".git").exists() {
                    break;
                }
            }
            if name == "__pycache__"
                && fs::read_dir(path)
                    .ok()?
                    .flatten()
                    .any(|f| f.path().extension().is_some_and(|ext| ext == "pyc"))
            {
                output(PythonCache, "*.pyc")
            } else if file(&path.join("CACHEDIR.TAG"))
                || name == ".pytest_cache" && directory(&path.join("v/cache"))
            {
                output(PythonCache, "Python cache")
            } else {
                None
            }
        }
        "ModuleCache.noindex"
        | "Index.noindex"
        | "Intermediates.noindex"
        | "Products"
        | "SourcePackages"
        | "Logs" => xcode_output(path),
        _ => None,
    }
}

fn contains_object(dir: &Path, depth: usize, budget: &mut usize) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file()
            && matches!(
                entry.path().extension().and_then(|s| s.to_str()),
                Some("o" | "obj")
            )
            || ft.is_dir() && depth > 0 && contains_object(&entry.path(), depth - 1, budget)
        {
            return true;
        }
    }
    false
}

pub(crate) fn inspect(path: &Path) -> Option<Output> {
    if !is_build_output_name(path) || !directory(path) {
        return None;
    }
    let result = describe(path)?;
    if [
        ".git",
        ".hg",
        ".svn",
        "Cargo.toml",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "pyvenv.cfg",
        "conda-meta",
        "pubspec.yaml",
        "Package.swift",
        "pyproject.toml",
        "CMakeLists.txt",
    ]
    .iter()
    .any(|m| path.join(m).exists())
    {
        return None;
    }
    Some(result)
}

// Only automatically move known generated trees. A positive directory marker
// alone is insufficient for mixed outputs (published dist, Swift checkouts, etc.).
pub(crate) fn can_rebuild(path: &Path, output: &Output) -> bool {
    use EnvKind::*;
    let kind = output.kind;
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let has = |marker: &str| file(&path.join(marker));
    let subdir = |marker: &str| directory(&path.join(marker));
    let signature = match kind {
        RustTarget | JavaBuild | FrontendCache => return true,
        CmakeBuild => {
            subdir("CMakeFiles")
                && read_small(&path.join("CMakeCache.txt")).is_some_and(|s| {
                    s.lines()
                        .filter_map(|line| line.strip_prefix("CMAKE_HOME_DIRECTORY:INTERNAL="))
                        .any(|source| {
                            fs::canonicalize(source).is_ok_and(|p| {
                                fs::canonicalize(&output.project).is_ok_and(|proj| p == proj)
                            })
                        })
                })
        }
        MakeBuild => true, // inspect() required Makefile and a compiled object.
        DotnetBuild if name == "obj" => {
            has("project.assets.json") || has(&format!("{}.nuget.dgspec.json", output.marker))
        }
        DotnetBuild => subdir("Debug") || subdir("Release"),
        DartBuild if name == ".dart_tool" => has("package_config.json"),
        DartBuild => [
            "flutter_assets",
            "web/assets",
            "unit_test_assets",
            "app/intermediates/flutter/debug/flutter_assets",
        ]
        .iter()
        .any(|dir| {
            has(&format!("{dir}/AssetManifest.bin")) || has(&format!("{dir}/AssetManifest.json"))
        }),
        SwiftBuild => {
            has("build.db")
                && (has("debug.yaml") || has("release.yaml") || has("workspace-state.json"))
        }
        ViteBuild if name == ".vite" => {
            has("deps/_metadata.json") || has("deps_ssr/_metadata.json")
        }
        ViteBuild if name == ".vite-temp" => true,
        ViteBuild => return false, // dist may be the only deployed copy.
        PythonCache if name == "__pycache__" => true,
        PythonCache if name == ".pytest_cache" => {
            subdir("v/cache") && (has("CACHEDIR.TAG") || has("README.md"))
        }
        PythonCache => read_small(&path.join("CACHEDIR.TAG"))
            .is_some_and(|s| s.starts_with("Signature: 8a477f597d28d172789f06886806bc55")),
        XcodeBuild => matches!(
            name,
            "ModuleCache.noindex" | "Index.noindex" | "Intermediates.noindex"
        ),
        _ => return false,
    };
    if !signature {
        return false;
    }
    let mut stack = vec![path.to_owned()];
    let mut evidence = false;
    let mut budget = 100_000usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            return false;
        };
        for entry in entries {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            let Ok(entry) = entry else {
                return false;
            };
            let Ok(ft) = entry.file_type() else {
                return false;
            };
            let Ok(f) = entry.file_name().into_string() else {
                return false;
            };
            let sub = entry.path();
            let rel = sub.strip_prefix(path).unwrap();
            if ft.is_dir() {
                if matches!(
                    f.as_str(),
                    ".git"
                        | ".svn"
                        | ".hg"
                        | ".venv"
                        | "checkouts"
                        | "repositories"
                        | "SourcePackages"
                        | "src"
                        | "Sources"
                        | "publish"
                        | "archives"
                ) || name == "__pycache__"
                {
                    return false;
                }
                stack.push(sub);
                continue;
            }
            if !ft.is_file() {
                return false;
            }
            let ext = sub.extension().and_then(|v| v.to_str()).unwrap_or("");
            let file_name = f.as_str();
            let known = match kind {
                PythonCache if name == "__pycache__" => {
                    let Some((module, _)) = f.split_once('.') else {
                        return false;
                    };
                    let parent = path.parent().unwrap();
                    let source = parent.join(format!("{module}.py"));
                    evidence = true;
                    ext == "pyc"
                        && !module.is_empty()
                        && (file(&source) || file(&parent.join(format!("{module}.pyw"))))
                }
                PythonCache if name == ".pytest_cache" => matches!(
                    file_name,
                    "CACHEDIR.TAG"
                        | "README.md"
                        | ".gitignore"
                        | "nodeids"
                        | "lastfailed"
                        | "stepwise"
                        | "durations"
                ),
                PythonCache if name == ".mypy_cache" => {
                    matches!(
                        file_name,
                        "CACHEDIR.TAG" | ".gitignore" | "cache.db" | "@plugins_snapshot.json"
                    ) || f.ends_with(".meta.json")
                        || f.ends_with(".data.json")
                }
                PythonCache => {
                    matches!(file_name, "CACHEDIR.TAG" | ".gitignore")
                        || f.bytes().all(|c| c.is_ascii_digit())
                }
                MakeBuild => matches!(
                    ext,
                    "o" | "obj" | "d" | "dep" | "lo" | "a" | "gcno" | "gcda"
                ),
                CmakeBuild => {
                    matches!(
                        file_name,
                        "CMakeCache.txt"
                            | "Makefile"
                            | "build.ninja"
                            | ".ninja_deps"
                            | ".ninja_log"
                            | "compile_commands.json"
                            | "install_manifest.txt"
                            | "cmake_install.cmake"
                            | "CTestTestfile.cmake"
                    ) || matches!(
                        ext,
                        "o" | "obj" | "d" | "a" | "so" | "dylib" | "lib" | "dll" | "pdb" | "exe"
                    ) || rel.starts_with("CMakeFiles")
                        && (matches!(
                            ext,
                            "cmake"
                                | "make"
                                | "ts"
                                | "internal"
                                | "txt"
                                | "log"
                                | "yaml"
                                | "ninja"
                                | "marks"
                                | "rsp"
                                | "bin"
                        ) || f.starts_with("CMake") && f.contains("CompilerId")
                            || matches!(file_name, "cmake.check_cache" | "a.out" | "a.exe"))
                }
                DotnetBuild => {
                    if ext == "dll" || f.ends_with(".deps.json") {
                        evidence = true;
                    }
                    matches!(
                        ext,
                        "dll" | "pdb" | "exe" | "cache" | "resources" | "binlog"
                    ) || f.ends_with(".deps.json")
                        || f.ends_with(".runtimeconfig.json")
                        || name == "obj"
                            && (matches!(
                                file_name,
                                "project.assets.json" | "project.nuget.cache" | "apphost"
                            ) || f.contains(".nuget.g.")
                                || f.ends_with(".nuget.dgspec.json")
                                || f.ends_with(".g.cs")
                                || f.ends_with(".AssemblyInfo.cs")
                                || f.ends_with(".AssemblyAttributes.cs")
                                || f.ends_with(".FileListAbsolute.txt")
                                || f.ends_with(".GeneratedMSBuildEditorConfig.editorconfig"))
                }
                DartBuild => {
                    matches!(
                        file_name,
                        "package_config.json"
                            | "package_graph.json"
                            | "package_config_subset"
                            | "version"
                            | "AssetManifest.bin"
                            | "AssetManifest.json"
                            | "FontManifest.json"
                            | "AssetManifest.bin.json"
                            | "NOTICES"
                            | "kernel_blob.bin"
                            | "vm_snapshot_data"
                            | "isolate_snapshot_data"
                            | "flutter_build.d"
                            | "outputs.json"
                            | "inputs.json"
                    ) || matches!(
                        ext,
                        "dill" | "d" | "stamp" | "depfile" | "o" | "so" | "class"
                    )
                }
                SwiftBuild => {
                    matches!(
                        file_name,
                        "build.db"
                            | "debug.yaml"
                            | "release.yaml"
                            | "workspace-state.json"
                            | "description.json"
                            | "output-file-map.json"
                            | "sources"
                    ) || matches!(
                        ext,
                        "o" | "d"
                            | "pcm"
                            | "swiftdeps"
                            | "swiftmodule"
                            | "swiftdoc"
                            | "swiftsourceinfo"
                            | "dia"
                            | "autolink"
                            | "swiftconstvalues"
                            | "priors"
                            | "swiftdeps~"
                    )
                }
                XcodeBuild => {
                    if matches!(ext, "pcm" | "o" | "swiftmodule") || rel.starts_with("DataStore") {
                        evidence = true;
                    }
                    matches!(
                        file_name,
                        "modules.timestamp" | "build.db" | "build.db-shm" | "build.db-wal"
                    ) || matches!(
                        ext,
                        "pcm"
                            | "o"
                            | "d"
                            | "dia"
                            | "swiftmodule"
                            | "swiftdeps"
                            | "swiftdoc"
                            | "swiftsourceinfo"
                            | "hmap"
                            | "priors"
                            | "dep"
                            | "pch"
                            | "swiftconstvalues"
                            | "resp"
                            | "scan"
                    ) || rel.starts_with("DataStore")
                        && rel.iter().any(|p| p == "records" || p == "units")
                        && f.rsplit_once('-').is_some_and(|(_, v)| {
                            v.len() >= 6 && v.bytes().all(|c| c.is_ascii_alphanumeric())
                        })
                }
                ViteBuild if name == ".vite-temp" => {
                    evidence = true;
                    f.starts_with("vite.config.")
                        && f.contains(".timestamp-")
                        && matches!(ext, "mjs" | "cjs" | "js")
                }
                ViteBuild if rel.starts_with("vitest") => file_name == "results.json",
                ViteBuild => {
                    (rel.starts_with("deps") || rel.starts_with("deps_ssr"))
                        && (matches!(file_name, "_metadata.json" | "package.json")
                            || matches!(ext, "js" | "mjs" | "map"))
                }
                _ => false,
            };
            if !known {
                return false;
            }
        }
    }
    !matches!(name, "bin" | "__pycache__" | ".vite-temp") && kind != XcodeBuild || evidence
}

pub(crate) fn verified(path: &Path) -> Option<Output> {
    inspect(path).filter(|o| can_rebuild(path, o))
}
