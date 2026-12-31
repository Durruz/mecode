//! PC-only LAN setup. No secrets go to the renderer or the paired browser.
use mecode_core::Hub;
use std::{fs, net::Ipv4Addr, path::Path, sync::Arc};
use tauri::State;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Network {
    ip: Ipv4Addr,
    name: String,
}

#[cfg(windows)]
fn powershell(script: &str, values: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").ok_or("Нет SystemRoot")?;
    let result=std::process::Command::new(Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .creation_flags(0x08000000).args(["-NoLogo","-NoProfile","-NonInteractive","-Command"])
        .arg(format!("$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);{script}"))
        .envs(values.iter().copied()).output().map_err(|e|e.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr)
            .chars()
            .take(500)
            .collect());
    }
    Ok(result.stdout)
}
#[cfg(not(any(windows, target_os = "linux")))]
fn powershell(_: &str, _: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    Err("Настройка сети доступна на Windows".into())
}

#[cfg(target_os = "linux")]
fn networks() -> Result<Vec<Network>, String> {
    use nix::ifaddrs::getifaddrs;
    use nix::net::if_::InterfaceFlags as Flags;
    let mut list = Vec::new();
    for iface in getifaddrs().map_err(|e| e.to_string())? {
        if !iface.flags.contains(Flags::IFF_UP | Flags::IFF_RUNNING)
            || iface.flags.intersects(Flags::IFF_LOOPBACK | Flags::IFF_POINTOPOINT)
        {
            continue;
        }
        let Some(ip) = iface.address.and_then(|a| a.as_sockaddr_in().map(|a| a.ip())) else { continue };
        let Some(mask) = iface.netmask.and_then(|a| a.as_sockaddr_in().map(|a| a.ip())) else { continue };
        if ip.is_private() && (1..=24).contains(&u32::from(mask).count_ones()) {
            list.push(Network { ip, name: iface.interface_name });
        }
    }
    Ok(list)
}

#[cfg(not(target_os = "linux"))]
fn networks() -> Result<Vec<Network>, String> {
    let data = powershell(
        r#"
    $active=@(Get-NetConnectionProfile | Where-Object NetworkCategory -eq Private | ForEach-Object {$_.InterfaceIndex})
    $list=@(Get-NetIPAddress -AddressFamily IPv4 -AddressState Preferred | Where-Object {$active -contains $_.InterfaceIndex -and $_.PrefixLength -le 24} | ForEach-Object {@{ip=$_.IPAddress;name=$_.InterfaceAlias}})
    ConvertTo-Json -InputObject $list -Compress"#,
        &[],
    )?;
    let mut list: Vec<Network> = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    list.retain(|n| n.ip.is_private());
    Ok(list)
}
#[tauri::command]
pub async fn lan_networks() -> Result<Vec<Network>, String> {
    tokio::task::spawn_blocking(networks)
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn lan_qr(lan: State<'_, mecode_server::Lan>) -> Result<Vec<Vec<bool>>, String> {
    let url = lan.status().await.url.ok_or("Сервер остановлен")?;
    let code = qrcode::QrCode::new(url.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .to_colors()
        .chunks(code.width())
        .map(|r| r.iter().map(|c| *c == qrcode::Color::Dark).collect())
        .collect())
}
fn prepare(base: &Path, ip: Ipv4Addr, port: u16, firewall: bool) -> Result<(), String> {
    if !networks()?.iter().any(|n| n.ip == ip) {
        return Err("Выберите частную сеть на этом компьютере".into());
    }
    #[cfg(target_os = "linux")]
    if firewall {
        let [a, b, c, _] = ip.octets();
        let subnet = format!("{a}.{b}.{c}.0/24");
        let ufw = "/usr/sbin/ufw";
        if !Path::new(ufw).is_file() {
            return Err(format!("Разрешите в брандмауэре TCP из {subnet} на {ip}:{port}. UFW не установлен."));
        }
        let status = std::process::Command::new("/usr/bin/pkexec")
            .args([ufw, "allow", "proto", "tcp", "from", &subnet, "to", &ip.to_string(), "port", &port.to_string()])
            .status().map_err(|e| e.to_string())?;
        return status.success().then_some(()).ok_or("Не удалось добавить правило UFW".into());
    }
    #[cfg(not(target_os = "linux"))]
    if firewall {
        let address = ip.to_string();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let port_string = port.to_string();
        powershell(
            r#"
        $ip=$env:MC_ADDR;$info=Get-NetIPAddress -IPAddress $ip | Select-Object -First 1
        if((Get-NetConnectionProfile -InterfaceIndex $info.InterfaceIndex).NetworkCategory -ne 'Private'){throw 'Not a private network'}
        $range=$ip.Substring(0,$ip.LastIndexOf('.'))+'.0/24';$rule='Mecode-LAN-HTTPS-8443'
        $rule="Mecode-LAN-HTTPS-$env:MC_PORT"
        $old=Get-NetFirewallRule -Name $rule -ErrorAction SilentlyContinue
        if ($old) {
            if (($old|Get-NetFirewallApplicationFilter).Program -ne $env:MC_PROGRAM) {throw 'Firewall rule belongs to another installation'}
            Remove-NetFirewallRule -Name $rule
        }
        New-NetFirewallRule -Name $rule -DisplayName 'Mecode - HTTPS chat (private LAN only)' -Program $env:MC_PROGRAM -Direction Inbound -Protocol TCP -LocalPort $env:MC_PORT -LocalAddress $ip -RemoteAddress $range -Profile Private -InterfaceAlias $info.InterfaceAlias -Action Allow -Enabled True -EdgeTraversalPolicy Block | Out-Null
        "#,
            &[
                ("MC_ADDR", &address),
                ("MC_PORT", &port_string),
                (
                    "MC_PROGRAM",
                    exe.to_str().ok_or("Некорректный путь приложения")?,
                ),
            ],
        )?;
        return Ok(());
    }
    create_identity(base, ip, port)
}

fn create_identity(base: &Path, ip: Ipv4Addr, port: u16) -> Result<(), String> {
    use std::io::Write;
    let address = ip.to_string();
    let live = base.join("lan-https");
    let staging = base.join(format!("lan-new-{}", uuid::Uuid::new_v4()));
    let backup = base.join(format!("lan-previous-{}", uuid::Uuid::new_v4()));
    let result = (|| -> Result<(), String> {
        #[cfg(unix)]
        let mut directory = fs::DirBuilder::new();
        #[cfg(not(unix))]
        let directory = fs::DirBuilder::new();
        let mut key = fs::OpenOptions::new();
        key.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            directory.mode(0o700);
            key.mode(0o600);
        }
        directory.create(&staging).map_err(|e| e.to_string())?;
        #[cfg(not(target_os = "linux"))]
        powershell(
            r#"
        $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        & "$env:SystemRoot\System32\icacls.exe" $env:MC_DIR '/inheritance:r' '/grant:r' ("*"+$sid+':(OI)(CI)F') '*S-1-5-18:(OI)(CI)F' | Out-Null
        if($LASTEXITCODE -ne 0){throw 'Could not protect the private key'}
        "#,
            &[("MC_DIR", staging.to_str().ok_or("Неверный путь к данным")?)],
        )?;
        let generated =
            rcgen::generate_simple_self_signed(vec![address.clone()]).map_err(|e| e.to_string())?;
        key.open(staging.join("server.key"))
            .and_then(|mut file| file.write_all(generated.signing_key.serialize_pem().as_bytes()))
            .map_err(|e| e.to_string())?;
        fs::write(staging.join("server.crt"), generated.cert.pem()).map_err(|e| e.to_string())?;
        fs::write(staging.join("port"), port.to_string()).map_err(|e| e.to_string())?;
        fs::write(staging.join("address"), address).map_err(|e| e.to_string())?;
        if live.exists() {
            // Never replace a directory containing unrelated data or an active server.
            for item in fs::read_dir(&live).map_err(|e| e.to_string())? {
                let item = item.map_err(|e| e.to_string())?;
                if !matches!(
                    item.file_name().to_str(),
                    Some("server.key" | "server.crt" | "address" | "port")
                ) || !item.file_type().map_err(|e| e.to_string())?.is_file()
                {
                    return Err("Остановите сервер и проверьте содержимое lan-https".into());
                }
            }
            fs::rename(&live, &backup).map_err(|e| e.to_string())?;
        }
        if let Err(e) = fs::rename(&staging, &live) {
            let _ = fs::rename(&backup, &live);
            return Err(e.to_string());
        }
        if backup.exists() {
            for name in ["server.key", "server.crt", "address", "port"] {
                let _ = fs::remove_file(backup.join(name));
            }
            let _ = fs::remove_dir(&backup);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}
#[tauri::command]
pub async fn lan_prepare(
    hub: State<'_, Arc<Hub>>,
    lan: State<'_, mecode_server::Lan>,
    ip: Ipv4Addr,
    firewall: bool,
    port: Option<u16>,
) -> Result<(), String> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = LOCK.lock().await;
    let port = port.unwrap_or(8443);
    if !(8443..=8449).contains(&port) {
        return Err("Выберите порт от 8443 до 8449".into());
    }
    let state = lan.status().await;
    if firewall {
        if state.url.as_deref() != Some(&format!("https://{ip}:{port}")) {
            return Err("Сервер не запущен по этому адресу".into());
        }
    } else if state.enabled {
        return Err("Сначала остановите сервер".into());
    }
    let base = hub.data_dir().to_owned();
    tokio::task::spawn_blocking(move || prepare(&base, ip, port, firewall))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_private_lan() {
    use std::os::unix::fs::PermissionsExt;
    assert!(networks().unwrap().iter().all(|n| n.ip.is_private()));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("lan-https");
    for port in [8443, 8444] {
        create_identity(dir.path(), Ipv4Addr::new(192,168,1,7), port).unwrap();
        assert_eq!(root.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(root.join("server.key").metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(root.join("port")).unwrap(), port.to_string());
    }
}
