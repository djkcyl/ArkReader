use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdate {
    current_version: String,
    version: String,
    available: bool,
    package_id: &'static str,
    download_url: String,
    release_url: String,
}

fn stable_version(value: &str) -> Option<[u64; 3]> {
    let values = value
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u64>, _>>()
        .ok()?;
    let parts: [u64; 3] = values.try_into().ok()?;
    (format!("{}.{}.{}", parts[0], parts[1], parts[2]) == value).then_some(parts)
}

fn package_id() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("windows-x64-setup.exe"),
        ("macos", "aarch64") => Ok("macos-arm64.dmg"),
        ("linux", "x86_64") => Ok("linux-x64.AppImage"),
        ("android", "aarch64") => Ok("android-arm64.apk"),
        ("android", _) => Ok("android-universal.apk"),
        _ => Err("当前平台暂未提供发行包。".into()),
    }
}

async fn json(client: &Client, url: &str) -> Result<Value, String> {
    let mut response = client
        .get(url)
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return Err("更新信息过大。".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

async fn site_release(client: &Client, package: &str) -> Result<String, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let build = json(
        client,
        &format!("https://ar.aunly.cn/build.json?check={stamp}"),
    )
    .await?;
    if build["preview"].as_bool() == Some(true) {
        return Err("网站当前为预览版。".into());
    }
    let version = build["version"]
        .as_str()
        .filter(|v| stable_version(v).is_some())
        .ok_or("网站版本信息无效。")?;
    let downloads = json(
        client,
        &format!("https://ar.aunly.cn/downloads/manifest.json?check={stamp}"),
    )
    .await?;
    let name = format!("ArkReader-{version}-{package}");
    if downloads["schema"] != 1
        || downloads["version"].as_str() != Some(version)
        || !downloads["packages"].as_array().is_some_and(|files| {
            files.iter().any(|file| {
                file["id"].as_str() == Some(package) && file["name"].as_str() == Some(&name)
            })
        })
    {
        return Err("网站发行文件尚未同步。".into());
    }
    Ok(version.to_owned())
}

async fn github_release(client: &Client, package: &str) -> Result<String, String> {
    let release = json(
        client,
        "https://api.github.com/repos/djkcyl/ArkReader/releases/latest",
    )
    .await?;
    if release["draft"].as_bool() != Some(false) || release["prerelease"].as_bool() != Some(false) {
        return Err("尚未取得正式发行版本。".into());
    }
    let version = release["tag_name"]
        .as_str()
        .and_then(|s| s.strip_prefix('v'))
        .filter(|v| stable_version(v).is_some())
        .ok_or("发行版本号无效。")?;
    let name = format!("ArkReader-{version}-{package}");
    if !release["assets"]
        .as_array()
        .is_some_and(|files| files.iter().any(|f| f["name"].as_str() == Some(&name)))
    {
        return Err("当前平台的发行包尚未就绪。".into());
    }
    Ok(version.to_owned())
}

pub async fn check(current_version: String) -> Result<AppUpdate, String> {
    let current = stable_version(&current_version).ok_or("当前程序版本号无效。")?;
    let package = package_id()?;
    let client = Client::builder()
        .user_agent(format!("ArkReader/{current_version}"))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let (version, mirrored) = match site_release(&client, package).await {
        Ok(version) => (version, true),
        Err(site) => (
            github_release(&client, package).await.map_err(|github| {
                format!("暂时无法检查程序更新。网站：{site}；GitHub：{github}")
            })?,
            false,
        ),
    };
    let release_url = format!("https://github.com/djkcyl/ArkReader/releases/tag/v{version}");
    Ok(AppUpdate {
        available: stable_version(&version).is_some_and(|latest| latest > current),
        download_url: if mirrored {
            "https://ar.aunly.cn/?page=downloads".into()
        } else {
            release_url.clone()
        },
        release_url,
        package_id: package,
        current_version,
        version,
    })
}
