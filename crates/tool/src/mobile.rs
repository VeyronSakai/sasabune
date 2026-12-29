//! Export to iOS and Android. Creates and builds Xcode and Gradle projects in
//! `target/mobile/<game>/`.
//!
//! The projects are recreated every time, so put settings in `games/<game>/mobile.json` and
//! `plugins/`.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::project;

const ANDROID_MIN_SDK: u32 = 28;
const ANDROID_SDK: u32 = 36;
const IOS_MIN: &str = "15.0";

/// The contents of `games/<game>/mobile.json`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// The name shown on the home screen.
    name: String,
    /// The name that identifies the app in the stores. Example: `com.example.game`
    id: String,
    version: String,
    build: u32,
    #[serde(default)]
    landscape: bool,
    /// A 1024x1024 PNG. The path is relative to the game's folder.
    icon: Option<String>,
    /// The Apple development team ID. Needed to install on a device.
    ios_team: Option<String>,
    /// Plugin folders, relative to the engine's folder.
    #[serde(default)]
    plugins: Vec<String>,
    /// Entries to add to `Info.plist`.
    #[serde(default)]
    ios_info: Map<String, Value>,
    /// `meta-data` to add to `AndroidManifest.xml`.
    #[serde(default)]
    android_meta_data: Map<String, Value>,
}

/// The contents of `plugins/<name>/plugin.json`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plugin {
    /// The name passed to `World::call_native`.
    name: String,
    ios: Option<IosPlugin>,
    android: Option<AndroidPlugin>,
    #[serde(skip)]
    dir: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IosPlugin {
    class: String,
    #[serde(default)]
    packages: Vec<SwiftPackage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwiftPackage {
    url: String,
    version: String,
    products: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AndroidPlugin {
    class: String,
    /// In the form `group:name:version`.
    #[serde(default)]
    dependencies: Vec<String>,
}

struct Build<'a> {
    root: &'a Path,
    game: &'a str,
    dir: PathBuf,
    settings: Settings,
    plugins: Vec<Plugin>,
    release: bool,
}

type Result<T> = std::result::Result<T, String>;

pub fn build(root: &Path, platform: &str, game: &str, options: &[&str]) -> Result<String> {
    if let Some(unknown) = options.iter().find(|option| !["--release", "--device"].contains(option))
    {
        return Err(format!("there is no option `{unknown}`"));
    }
    let dir = project::check_game(root, game)?;
    let settings: Settings = read_json(&dir.join("mobile.json"))?;
    let plugins = settings
        .plugins
        .iter()
        .map(|path| {
            let dir = root.join(path);
            Ok(Plugin { dir: dir.clone(), ..read_json(&dir.join("plugin.json"))? })
        })
        .collect::<Result<_>>()?;
    let release = options.contains(&"--release");
    let build = Build { root, game, dir, settings, plugins, release };
    build.check_settings()?;
    match platform {
        "ios" => build.ios(options.contains(&"--device")),
        "android" => build.android(),
        _ => Err(format!("cannot build for `{platform}`. Use ios or android")),
    }
}

impl Build<'_> {
    /// Validate the format of anything written verbatim into generated files.
    fn check_settings(&self) -> Result<()> {
        let word = |text: &str| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let Settings { id, version, ios_team, .. } = &self.settings;
        if !word(id) || !id.contains('.') || !word(version) {
            return Err("the id or version in mobile.json is malformed".into());
        }
        if ios_team.as_deref().is_some_and(|team| !word(team)) {
            return Err("the ios_team in mobile.json is malformed".into());
        }
        let mut names = BTreeSet::new();
        for plugin in &self.plugins {
            let ios = plugin.ios.iter().map(|ios| &ios.class);
            let android = plugin.android.iter().map(|android| &android.class);
            if !ios.chain(android).chain([&plugin.name]).all(|text| word(text)) {
                return Err(format!("{}: the name or class is malformed", plugin.dir.display()));
            }
            if !names.insert(&plugin.name) {
                return Err(format!("two plugins are named `{}`", plugin.name));
            }
        }
        Ok(())
    }

    fn output(&self, platform: &str) -> Result<PathBuf> {
        let output = self.root.join("target/mobile").join(self.game).join(platform);
        fs::create_dir_all(&output).map_err(|error| error.to_string())?;
        Ok(output)
    }

    /// Builds the game's library and returns the location of the resulting file.
    fn cargo(
        &self,
        target: &str,
        kind: &str,
        args: &[&str],
        env: &[(String, OsString)],
    ) -> Result<PathBuf> {
        let work = self.root.join("target/mobile/cargo");
        let mut command = Command::new("cargo");
        command.current_dir(self.root).envs(env.iter().cloned());
        command.args(["rustc", "--quiet", "--package", self.game, "--lib"]);
        command.args(["--crate-type", kind, "--target", target, "--target-dir"]).arg(&work);
        if self.release {
            command.arg("--release");
        }
        command.arg("--").args(args);
        run(&mut command)?;
        let extension = if kind == "staticlib" { "a" } else { "so" };
        let profile = if self.release { "release" } else { "debug" };
        Ok(work.join(target).join(profile).join(format!("lib{}.{extension}", self.game)))
    }

    fn icon(&self) -> Option<PathBuf> {
        self.settings.icon.as_ref().map(|icon| self.dir.join(icon))
    }

    fn ios(&self, device: bool) -> Result<String> {
        let (target, platform) = if device {
            ("aarch64-apple-ios", "iphoneos")
        } else {
            ("aarch64-apple-ios-sim", "iphonesimulator")
        };
        let library = self.cargo(target, "staticlib", &[], &[])?;
        let output = self.output("ios")?;
        fresh(&output.join("Sources"))?;
        fresh(&output.join("assets"))?;
        copy(&library, &output.join("lib").join(platform).join("libgame.a"))?;
        copy_dir(&self.dir.join("assets"), &output.join("assets"))?;
        write(&output.join("Sources/main.swift"), include_str!("template/ios/main.swift"))?;
        write(&output.join("engine.h"), include_str!("template/ios/engine.h"))?;

        let plugins: Vec<(&Plugin, &IosPlugin)> =
            self.plugins.iter().filter_map(|plugin| Some((plugin, plugin.ios.as_ref()?))).collect();
        let mut entries = String::new();
        for (plugin, ios) in &plugins {
            copy_dir(&plugin.dir.join("ios"), &output.join("Sources").join(&plugin.name))?;
            entries += &format!("        {:?}: {}(),\n", plugin.name, ios.class);
        }
        let entries = if entries.is_empty() { "        :\n".into() } else { entries };
        let swift =
            format!("func makePlugins() -> [String: EnginePlugin] {{\n    [\n{entries}    ]\n}}\n");
        write(&output.join("Sources/Plugins.swift"), &swift)?;
        if let Some(icon) = self.icon() {
            let catalog = output.join("Sources/Assets.xcassets");
            copy(&icon, &catalog.join("AppIcon.appiconset/icon.png"))?;
            let image = json!({ "filename": "icon.png", "idiom": "universal", "platform": "ios", "size": "1024x1024" });
            let info = json!({ "author": "xcode", "version": 1 });
            let contents = json!({ "images": [image], "info": info }).to_string();
            write(&catalog.join("AppIcon.appiconset/Contents.json"), &contents)?;
            write(&catalog.join("Contents.json"), &json!({ "info": info }).to_string())?;
        }
        write(&output.join("Info.plist"), &self.info_plist())?;
        let packages = plugins.iter().flat_map(|(_, ios)| &ios.packages);
        let project = output.join("App.xcodeproj");
        write(&project.join("project.pbxproj"), &self.xcode_project(packages))?;

        if device && self.settings.ios_team.is_none() {
            return Ok(format!(
                "Created {}. To install it on a device, open it in Xcode and choose a development team, or set ios_team in mobile.json.",
                project.display()
            ));
        }
        let configuration = if self.release { "Release" } else { "Debug" };
        let mut command = Command::new("xcodebuild");
        command.arg("-project").arg(&project).args(["-scheme", "App", "-quiet"]);
        command.args(["-configuration", configuration, "-sdk", platform, "-derivedDataPath"]);
        command.arg(output.join("build")).arg("build");
        // Allow using a different Xcode from cargo, which also builds parts for macOS.
        if let Some(xcode) = env::var_os("IOS_DEVELOPER_DIR") {
            command.env("DEVELOPER_DIR", xcode);
        }
        run(&mut command)?;
        let app = output.join(format!("build/Build/Products/{configuration}-{platform}/App.app"));
        Ok(app.display().to_string())
    }

    fn info_plist(&self) -> String {
        let orientations = if self.settings.landscape {
            json!(["UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"])
        } else {
            json!(["UIInterfaceOrientationPortrait"])
        };
        let mut info = json!({
            "CFBundleDevelopmentRegion": "ja",
            "CFBundleDisplayName": self.settings.name,
            "CFBundleExecutable": "$(EXECUTABLE_NAME)",
            "CFBundleIdentifier": "$(PRODUCT_BUNDLE_IDENTIFIER)",
            "CFBundleInfoDictionaryVersion": "6.0",
            "CFBundleName": self.settings.name,
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": self.settings.version,
            "CFBundleVersion": self.settings.build.to_string(),
            "LSRequiresIPhoneOS": true,
            // Apps built with the iOS 27 SDK crash at launch without this.
            "UIApplicationSceneManifest": {
                "UIApplicationSupportsMultipleScenes": false,
                "UISceneConfigurations": {
                    "UIWindowSceneSessionRoleApplication": [{ "UISceneConfigurationName": "Default" }],
                },
            },
            "UILaunchScreen": {},
            "UIRequiresFullScreen": true,
            "UIStatusBarHidden": true,
            "UIViewControllerBasedStatusBarAppearance": false,
            "UISupportedInterfaceOrientations": orientations,
        });
        if let Some(info) = info.as_object_mut() {
            info.extend(self.settings.ios_info.clone());
        }
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">{}</plist>\n",
            plist(&info)
        )
    }

    fn xcode_project<'a>(&self, packages: impl Iterator<Item = &'a SwiftPackage>) -> String {
        let [mut references, mut products, mut files, mut objects] = [const { String::new() }; 4];
        for (index, package) in packages.enumerate() {
            let reference = format!("B{index:07}0000000000000000");
            references += &format!("{reference}, ");
            objects += &format!(
                "{reference} = {{isa = XCRemoteSwiftPackageReference; repositoryURL = {:?}; \
                 requirement = {{kind = exactVersion; version = {:?}; }}; }};\n",
                package.url, package.version
            );
            for (at, product) in package.products.iter().enumerate() {
                let [dependency, file] =
                    ['C', 'D'].map(|kind| format!("{kind}{index:07}{at:08}00000000"));
                products += &format!("{dependency}, ");
                files += &format!("{file}, ");
                objects += &format!(
                    "{dependency} = {{isa = XCSwiftPackageProductDependency; package = {reference}; productName = {product:?}; }};\n\
                     {file} = {{isa = PBXBuildFile; productRef = {dependency}; }};\n"
                );
            }
        }
        // What `native-static-libs` lists.
        let frameworks = [
            "AudioToolbox",
            "AVFAudio",
            "CoreAudio",
            "CoreFoundation",
            "CoreGraphics",
            "Foundation",
            "Metal",
            "QuartzCore",
            "UIKit",
        ];
        let frameworks = frameworks.map(|name| format!("\"-framework\", {name}, ")).concat();
        let team = self.settings.ios_team.as_deref().unwrap_or("\"\"");
        let icon = if self.settings.icon.is_some() { "AppIcon" } else { "\"\"" };
        let settings = format!(
            "ASSETCATALOG_COMPILER_APPICON_NAME = {icon}; CODE_SIGN_STYLE = Automatic; DEVELOPMENT_TEAM = {team}; \
             INFOPLIST_FILE = Info.plist; IPHONEOS_DEPLOYMENT_TARGET = {IOS_MIN}; ARCHS = arm64; \
             PRODUCT_BUNDLE_IDENTIFIER = {id}; PRODUCT_NAME = \"$(TARGET_NAME)\"; SDKROOT = iphoneos; \
             SWIFT_OBJC_BRIDGING_HEADER = engine.h; SWIFT_VERSION = 5.0; TARGETED_DEVICE_FAMILY = \"1,2\"; \
             ENABLE_USER_SCRIPT_SANDBOXING = YES; LD_RUNPATH_SEARCH_PATHS = \"$(inherited) @executable_path/Frameworks\"; \
             OTHER_LDFLAGS = (\"$(inherited)\", \"$(PROJECT_DIR)/lib/$(PLATFORM_NAME)/libgame.a\", {frameworks}\"-liconv\", \"-lobjc\", ); ",
            id = quote(&self.settings.id),
        );
        include_str!("template/ios/project.pbxproj")
            .replace("PACKAGE_REFERENCES", &format!("packageReferences = ({references}); "))
            .replace("PACKAGE_PRODUCTS", &format!("packageProductDependencies = ({products}); "))
            .replace("PACKAGE_BUILD_FILES", &files)
            .replace("PACKAGE_OBJECTS", &objects)
            .replace("TARGET_SETTINGS", &settings)
    }

    fn android(&self) -> Result<String> {
        let sdk = android_sdk()?;
        let tools = android_ndk(&sdk)?;
        let clang = format!("aarch64-linux-android{ANDROID_MIN_SDK}-clang");
        let env = [
            ("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", clang.clone()),
            ("CC_aarch64_linux_android", clang.clone()),
            ("CXX_aarch64_linux_android", clang + "++"),
            ("AR_aarch64_linux_android", "llvm-ar".into()),
        ]
        .map(|(name, tool)| (name.to_owned(), tools.join(tool).into_os_string()));
        // Google Play requires support for 16 KB memory pages.
        let library = self.cargo(
            "aarch64-linux-android",
            "cdylib",
            &["-Clink-arg=-Wl,-z,max-page-size=16384"],
            &env,
        )?;

        let output = self.output("android")?;
        let main = output.join("app/src/main");
        fresh(&main)?;
        let packed = main.join("jniLibs/arm64-v8a/libgame.so");
        copy(&library, &packed)?;
        run(Command::new(tools.join("llvm-strip")).arg("--strip-debug").arg(&packed))?;
        copy_dir(&self.dir.join("assets"), &main.join("assets/game"))?;
        let mut files = Vec::new();
        list(&main.join("assets/game"), "", &mut files)?;
        write(&main.join("assets/files.json"), &json!(files).to_string())?;

        let java = main.join("java");
        write(
            &java.join("engine/MainActivity.java"),
            include_str!("template/android/MainActivity.java"),
        )?;
        write(&java.join("engine/Plugin.java"), include_str!("template/android/Plugin.java"))?;
        let (mut entries, mut dependencies) = (String::new(), String::new());
        for plugin in &self.plugins {
            let Some(android) = &plugin.android else { continue };
            let package = android.class.rsplit_once('.').map_or("", |(package, _)| package);
            copy_dir(&plugin.dir.join("android"), &java.join(package.replace('.', "/")))?;
            entries +=
                &format!("        plugins.put({:?}, new {}());\n", plugin.name, android.class);
            for dependency in &android.dependencies {
                dependencies += &format!("    implementation({dependency:?})\n");
            }
        }
        let plugins = format!(
            "package engine;\n\nimport java.util.LinkedHashMap;\nimport java.util.Map;\n\n\
             final class Plugins {{\n    static Map<String, Plugin> create() {{\n        \
             Map<String, Plugin> plugins = new LinkedHashMap<>();\n{entries}        return plugins;\n    }}\n}}\n"
        );
        write(&java.join("engine/Plugins.java"), &plugins)?;
        if let Some(icon) = self.icon() {
            copy(&icon, &main.join("res/mipmap-xxxhdpi/ic_launcher.png"))?;
        }
        write(&main.join("AndroidManifest.xml"), &self.android_manifest())?;
        write(&output.join("app/build.gradle.kts"), &self.gradle_app(&dependencies))?;
        write(
            &output.join("settings.gradle.kts"),
            include_str!("template/android/settings.gradle.kts"),
        )?;
        write(&output.join("gradle.properties"), "android.useAndroidX=true\n")?;

        let (task, result) = if self.release {
            ("bundleRelease", "bundle/release/app-release.aab")
        } else {
            ("assembleDebug", "apk/debug/app-debug.apk")
        };
        let gradle = env::var_os("GRADLE").unwrap_or_else(|| "gradle".into());
        let mut command = Command::new(gradle);
        command.arg("--project-dir").arg(&output).args(["--quiet", "--no-daemon", task]);
        run(command.env("ANDROID_HOME", &sdk))?;
        let result = output.join("app/build/outputs").join(result).display().to_string();
        let note = if self.release {
            "\nThe app is not signed. Sign it with your own key before publishing."
        } else {
            ""
        };
        Ok(result + note)
    }

    fn android_manifest(&self) -> String {
        let orientation = if self.settings.landscape { "sensorLandscape" } else { "portrait" };
        let icon =
            if self.settings.icon.is_some() { "android:icon=\"@mipmap/ic_launcher\"" } else { "" };
        let meta_data = |(name, value): (&str, &str)| {
            format!(
                "<meta-data android:name=\"{}\" android:value=\"{}\" />\n            ",
                escape(name),
                escape(value)
            )
        };
        let extra: String = self
            .settings
            .android_meta_data
            .iter()
            .map(|(name, value)| {
                let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                meta_data((name, &text))
            })
            .collect();
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-feature android:glEsVersion="0x00030000" android:required="true" />
    <application android:label="{name}" {icon} android:hasCode="true"
        android:theme="@android:style/Theme.DeviceDefault.NoActionBar.Fullscreen">
            {extra}<activity android:name="engine.MainActivity" android:exported="true"
            android:launchMode="singleTask" android:screenOrientation="{orientation}"
            android:configChanges="orientation|screenSize|smallestScreenSize|screenLayout|keyboard|keyboardHidden|navigation|uiMode|density|locale|layoutDirection|fontScale">
            <meta-data android:name="android.app.lib_name" android:value="game" />
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
"#,
            name = escape(&self.settings.name),
        )
    }

    fn gradle_app(&self, dependencies: &str) -> String {
        let Settings { id, version, build, .. } = &self.settings;
        format!(
            r#"plugins {{
    id("com.android.application")
}}

android {{
    namespace = "{id}"
    compileSdk = {ANDROID_SDK}
    defaultConfig {{
        applicationId = "{id}"
        minSdk = {ANDROID_MIN_SDK}
        targetSdk = {ANDROID_SDK}
        versionCode = {build}
        versionName = "{version}"
    }}
    compileOptions {{
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }}
    // Scene names may start with `.` or `_`.
    androidResources {{
        ignoreAssetsPattern = ""
    }}
}}

dependencies {{
{dependencies}}}
"#
        )
    }
}

fn android_sdk() -> Result<PathBuf> {
    let home = || env::var_os("HOME").map(PathBuf::from);
    env::var_os("ANDROID_HOME")
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join("Library/Android/sdk")))
        .into_iter()
        .chain(home().map(|home| home.join("Android/Sdk")))
        .find(|path| path.is_dir())
        .ok_or_else(|| "Android SDK not found. Set ANDROID_HOME to its location".into())
}

/// The NDK folder that contains the compiler and other tools.
fn android_ndk(sdk: &Path) -> Result<PathBuf> {
    let newest = || {
        let entries = fs::read_dir(sdk.join("ndk")).ok()?;
        entries.filter_map(|entry| Some(entry.ok()?.path())).max()
    };
    let ndk = env::var_os("ANDROID_NDK_HOME").map(PathBuf::from).or_else(newest);
    let ndk = ndk.ok_or("Android NDK not found. Set ANDROID_NDK_HOME to its location")?;
    let hosts = fs::read_dir(ndk.join("toolchains/llvm/prebuilt"))
        .map_err(|error| format!("{}: {error}", ndk.display()))?;
    let host =
        hosts.filter_map(|entry| Some(entry.ok()?.path())).find(|path| path.join("bin").is_dir());
    host.map(|host| host.join("bin")).ok_or_else(|| "the NDK has no compiler".into())
}

fn run(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|error| format!("cannot run {program}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let [stdout, stderr] =
        [&output.stdout, &output.stderr].map(|text| String::from_utf8_lossy(text));
    Err(format!("{program} failed\n{stdout}{stderr}"))
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

/// Empties the folder that holds the generated files.
fn fresh(dir: &Path) -> Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))
}

/// Does not write if the contents are the same. Writing would cause unchanged things to be rebuilt.
fn write(path: &Path, text: &str) -> Result<()> {
    if fs::read_to_string(path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(path, text))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    to.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::copy(from, to))
        .map(|_| ())
        .map_err(|error| format!("cannot copy {}: {error}", from.display()))
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    let mut files = Vec::new();
    list(from, "", &mut files)?;
    files.iter().try_for_each(|file| copy(&from.join(file), &to.join(file)))
}

/// Like `Assets::open`, excludes anything starting with `.`.
fn list(dir: &Path, prefix: &str, files: &mut Vec<String>) -> Result<()> {
    let fail = |error: std::io::Error| format!("{}: {error}", dir.display());
    for entry in fs::read_dir(dir).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}{name}");
        if entry.file_type().map_err(fail)?.is_dir() {
            list(&entry.path(), &format!("{path}/"), files)?;
        } else {
            files.push(path);
        }
    }
    files.sort();
    Ok(())
}

fn quote(text: &str) -> String {
    format!("\"{text}\"")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn plist(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(value) => format!("<{value}/>"),
        Value::Number(value) if value.is_f64() => format!("<real>{value}</real>"),
        Value::Number(value) => format!("<integer>{value}</integer>"),
        Value::String(value) => format!("<string>{}</string>", escape(value)),
        Value::Array(values) => {
            format!("<array>{}</array>", values.iter().map(plist).collect::<String>())
        }
        Value::Object(values) => {
            let item = |(key, value): (&String, &Value)| {
                format!("<key>{}</key>{}", escape(key), plist(value))
            };
            format!("<dict>{}</dict>", values.iter().map(item).collect::<String>())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 名前の記号を_xml_に合わせて書く() {
        let value = json!({ "a": "<A & \"B\">", "b": [true, 1, 0.5] });
        assert_eq!(
            plist(&value),
            "<dict><key>a</key><string>&lt;A &amp; &quot;B&quot;&gt;</string>\
             <key>b</key><array><true/><integer>1</integer><real>0.5</real></array></dict>"
        );
    }
}
