use chrono::{DateTime, Local};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Protocol {
    Tcp4,
    Tcp6,
    Udp4,
    Udp6,
}

impl Protocol {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Tcp4 => "TCP",
            Self::Tcp6 => "TCP6",
            Self::Udp4 => "UDP",
            Self::Udp6 => "UDP6",
        }
    }

    pub fn is_ipv6(&self) -> bool {
        matches!(self, Self::Tcp6 | Self::Udp6)
    }

    pub fn is_udp(&self) -> bool {
        matches!(self, Self::Udp4 | Self::Udp6)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SocketEntry {
    pub id: String,
    pub proto: Protocol,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: String,
    pub memory_mb: f64,
    pub cpu_percent: f32,
    pub service: String,
    pub is_new: bool,
}

impl SocketEntry {
    pub fn is_listening(&self) -> bool {
        self.state == "LISTENING" || self.proto.is_udp()
    }

    pub fn is_established(&self) -> bool {
        self.state == "ESTABLISHED"
    }

    pub fn is_active(&self) -> bool {
        !self.is_listening()
    }

    pub fn local_endpoint(&self, masked: bool) -> String {
        let addr = mask_addr(&self.local_addr, masked);
        if self.proto.is_ipv6() {
            format!("[{}]:{}", addr, self.local_port)
        } else {
            format!("{}:{}", addr, self.local_port)
        }
    }

    pub fn remote_endpoint(&self, masked: bool) -> String {
        if self.remote_addr == "*" || (self.remote_port == 0 && (self.remote_addr == "0.0.0.0" || self.remote_addr == "::")) {
            return "*:*".to_string();
        }
        let addr = mask_addr(&self.remote_addr, masked);
        if self.proto.is_ipv6() {
            format!("[{}]:{}", addr, self.remote_port)
        } else {
            format!("{}:{}", addr, self.remote_port)
        }
    }

    pub fn copyable_local(&self) -> String {
        let host = match self.local_addr.as_str() {
            "0.0.0.0" | "::" | "*" => "127.0.0.1",
            other => other,
        };
        if host.contains(':') {
            format!("[{}]:{}", host, self.local_port)
        } else {
            format!("{}:{}", host, self.local_port)
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InterfaceStats {
    pub name: String,
    pub rx_kbs: f64,
    pub tx_kbs: f64,
    pub total_rx_mb: f64,
    pub total_tx_mb: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetrySample {
    pub timestamp: DateTime<Local>,
    pub listening_count: usize,
    pub established_count: usize,
    pub active_count: usize,
    pub udp_count: usize,
    pub rx_kbs: f64,
    pub tx_kbs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanSnapshot {
    pub host_name: String,
    pub captured_at: DateTime<Local>,
    pub sockets: Vec<SocketEntry>,
    pub interfaces: Vec<InterfaceStats>,
    pub listening_count: usize,
    pub established_count: usize,
    pub active_count: usize,
    pub udp_count: usize,
    pub rx_kbs: f64,
    pub tx_kbs: f64,
}

impl ScanSnapshot {
    pub fn empty() -> Self {
        Self {
            host_name: System::host_name().unwrap_or_else(|| "LOCALHOST".into()),
            captured_at: Local::now(),
            sockets: Vec::new(),
            interfaces: Vec::new(),
            listening_count: 0,
            established_count: 0,
            active_count: 0,
            udp_count: 0,
            rx_kbs: 0.0,
            tx_kbs: 0.0,
        }
    }
}

pub enum ScanCommand {
    ScanNow,
    SetInterval(Option<Duration>),
    Shutdown,
}

pub struct ScannerHandle {
    pub cmd_tx: Sender<ScanCommand>,
    pub snap_rx: Receiver<ScanSnapshot>,
}

impl ScannerHandle {
    pub fn start(ctx: egui::Context, initial_interval: Option<Duration>) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ScanCommand>();
        let (snap_tx, snap_rx) = mpsc::channel::<ScanSnapshot>();

        thread::spawn(move || {
            let host_name = System::host_name().unwrap_or_else(|| "LOCALHOST".into());
            let mut sys = System::new();
            let mut networks = Networks::new_with_refreshed_list();
            let mut interval = initial_interval;
            let mut prev_listening: HashSet<(Protocol, u16, u32)> = HashSet::new();
            let mut first_scan = true;
            let mut last_net_tick = Instant::now();

            loop {
                let snap = collect_snapshot(
                    &host_name,
                    &mut sys,
                    &mut networks,
                    &mut prev_listening,
                    first_scan,
                    &mut last_net_tick,
                );
                first_scan = false;

                if snap_tx.send(snap).is_err() {
                    break;
                }
                ctx.request_repaint();

                // Wait for next tick or command
                match interval {
                    Some(dur) => match cmd_rx.recv_timeout(dur) {
                        Ok(ScanCommand::ScanNow) => continue,
                        Ok(ScanCommand::SetInterval(new_iv)) => {
                            interval = new_iv;
                        }
                        Ok(ScanCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => continue,
                    },
                    None => match cmd_rx.recv() {
                        Ok(ScanCommand::ScanNow) => continue,
                        Ok(ScanCommand::SetInterval(new_iv)) => {
                            interval = new_iv;
                        }
                        Ok(ScanCommand::Shutdown) | Err(_) => break,
                    },
                }
            }
        });

        Self { cmd_tx, snap_rx }
    }

    pub fn scan_now(&self) {
        let _ = self.cmd_tx.send(ScanCommand::ScanNow);
    }

    pub fn set_interval(&self, interval: Option<Duration>) {
        let _ = self.cmd_tx.send(ScanCommand::SetInterval(interval));
    }
}

impl Drop for ScannerHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(ScanCommand::Shutdown);
    }
}

fn collect_snapshot(
    host_name: &str,
    sys: &mut System,
    networks: &mut Networks,
    prev_listening: &mut HashSet<(Protocol, u16, u32)>,
    first_scan: bool,
    last_net_tick: &mut Instant,
) -> ScanSnapshot {
    // 1. Refresh processes (CPU, memory, exe path)
    let refresh_kind = ProcessRefreshKind::new()
        .with_cpu()
        .with_memory()
        .with_exe(UpdateKind::OnlyIfNotSet);
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind);

    let mut proc_map: HashMap<u32, (String, String, f64, f32)> = HashMap::new();
    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        let name = proc_info.name().to_string_lossy().to_string();
        let exe = proc_info
            .exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mem_mb = proc_info.memory() as f64 / 1_048_576.0;
        let cpu = proc_info.cpu_usage();
        proc_map.insert(pid_u32, (name, exe, mem_mb, cpu));
    }

    // 2. Refresh network throughput deltas
    let dt = last_net_tick.elapsed().as_secs_f64().max(0.15);
    networks.refresh();
    *last_net_tick = Instant::now();

    let mut total_rx_kbs = 0.0_f64;
    let mut total_tx_kbs = 0.0_f64;
    let mut interfaces: Vec<InterfaceStats> = Vec::new();
    for (name, data) in networks.iter() {
        let rx_kbs = if first_scan {
            0.0
        } else {
            (data.received() as f64 / 1024.0) / dt
        };
        let tx_kbs = if first_scan {
            0.0
        } else {
            (data.transmitted() as f64 / 1024.0) / dt
        };
        total_rx_kbs += rx_kbs;
        total_tx_kbs += tx_kbs;
        interfaces.push(InterfaceStats {
            name: name.clone(),
            rx_kbs,
            tx_kbs,
            total_rx_mb: data.total_received() as f64 / 1_048_576.0,
            total_tx_mb: data.total_transmitted() as f64 / 1_048_576.0,
        });
    }
    interfaces.sort_by(|a, b| {
        (b.rx_kbs + b.tx_kbs)
            .partial_cmp(&(a.rx_kbs + a.tx_kbs))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                (b.total_rx_mb + b.total_tx_mb)
                    .partial_cmp(&(a.total_rx_mb + a.total_tx_mb))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    // 3. Run `netstat -ano` cleanly without console flash
    let mut sockets = parse_netstat_ano(&proc_map);

    let mut cur_listening: HashSet<(Protocol, u16, u32)> = HashSet::new();
    let mut listening_count = 0usize;
    let mut established_count = 0usize;
    let mut active_count = 0usize;
    let mut udp_count = 0usize;

    for s in &mut sockets {
        if s.proto.is_udp() {
            udp_count += 1;
        }
        if s.is_listening() {
            listening_count += 1;
            let key = (s.proto, s.local_port, s.pid);
            cur_listening.insert(key);
            if !first_scan && !prev_listening.contains(&key) {
                s.is_new = true;
            }
        } else {
            active_count += 1;
            if s.is_established() {
                established_count += 1;
            }
        }
    }
    *prev_listening = cur_listening;

    // Sort cleanly: local port ascending, then protocol, then state, then remote port
    sockets.sort_by(|a, b| {
        a.local_port
            .cmp(&b.local_port)
            .then_with(|| a.proto.label().cmp(b.proto.label()))
            .then_with(|| a.state.cmp(&b.state))
            .then_with(|| a.remote_port.cmp(&b.remote_port))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    ScanSnapshot {
        host_name: host_name.to_string(),
        captured_at: Local::now(),
        sockets,
        interfaces,
        listening_count,
        established_count,
        active_count,
        udp_count,
        rx_kbs: total_rx_kbs,
        tx_kbs: total_tx_kbs,
    }
}

fn parse_netstat_ano(
    proc_map: &HashMap<u32, (String, String, f64, f32)>,
) -> Vec<SocketEntry> {
    let mut cmd = Command::new("netstat");
    cmd.arg("-ano");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut sockets = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let proto_raw = parts[0].to_ascii_uppercase();
        if proto_raw != "TCP" && proto_raw != "UDP" {
            continue;
        }

        let (local_addr, local_port) = match split_host_port(parts[1]) {
            Some(v) => v,
            None => continue,
        };

        let (remote_addr, remote_port) = split_host_port(parts[2]).unwrap_or(("*".into(), 0));

        let (state, pid_str) = if proto_raw == "TCP" {
            if parts.len() >= 5 {
                (parts[3].to_ascii_uppercase(), parts[4])
            } else {
                ("UNKNOWN".to_string(), parts[3])
            }
        } else {
            ("BOUND".to_string(), parts[parts.len() - 1])
        };

        let pid: u32 = pid_str.parse().unwrap_or(0);
        let is_v6 = local_addr.contains(':') || remote_addr.contains(':');
        let proto = match (proto_raw.as_str(), is_v6) {
            ("TCP", false) => Protocol::Tcp4,
            ("TCP", true) => Protocol::Tcp6,
            ("UDP", false) => Protocol::Udp4,
            _ => Protocol::Udp6,
        };

        let (process_name, exe_path, memory_mb, cpu_percent) = match proc_map.get(&pid) {
            Some((name, exe, mem, cpu)) => (name.clone(), exe.clone(), *mem, *cpu),
            None => {
                let fallback = match pid {
                    0 => "System Idle".to_string(),
                    4 => "System".to_string(),
                    _ => format!("pid:{}", pid),
                };
                (fallback, String::new(), 0.0, 0.0)
            }
        };

        let svc = classify_service(local_port);
        let service = if svc == "—" && remote_port > 0 {
            classify_service(remote_port).to_string()
        } else {
            svc.to_string()
        };

        let id = format!(
            "{}|{}:{}|{}:{}|{}|{}",
            proto.label(),
            local_addr,
            local_port,
            remote_addr,
            remote_port,
            state,
            pid
        );

        sockets.push(SocketEntry {
            id,
            proto,
            local_addr,
            local_port,
            remote_addr,
            remote_port,
            state,
            pid,
            process_name,
            exe_path,
            memory_mb,
            cpu_percent,
            service,
            is_new: false,
        });
    }

    sockets
}

fn split_host_port(endpoint: &str) -> Option<(String, u16)> {
    if endpoint == "*:*" {
        return Some(("*".to_string(), 0));
    }
    let (host_raw, port_str) = endpoint.rsplit_once(':')?;
    let host = host_raw.trim_start_matches('[').trim_end_matches(']');
    // Strip Windows IPv6 scope id (e.g. %12) for cleaner display
    let clean_host = host.split('%').next().unwrap_or(host);
    let port = if port_str == "*" {
        0
    } else {
        port_str.parse::<u16>().ok()?
    };
    Some((clean_host.to_string(), port))
}

/// Well-known port & developer service classifier.
pub fn classify_service(port: u16) -> &'static str {
    match port {
        20 | 21 => "FTP",
        22 => "SSH",
        23 => "TELNET",
        25 | 587 => "SMTP",
        53 => "DNS",
        67 | 68 => "DHCP",
        80 => "HTTP",
        110 => "POP3",
        123 => "NTP",
        135 => "MSRPC",
        137 | 138 | 139 => "NETBIOS",
        143 => "IMAP",
        161 | 162 => "SNMP",
        389 => "LDAP",
        443 => "HTTPS",
        445 => "SMB",
        465 => "SMTPS",
        514 => "SYSLOG",
        636 => "LDAPS",
        993 => "IMAPS",
        995 => "POP3S",
        1080 => "SOCKS",
        1433 => "MSSQL",
        1521 => "ORACLE",
        1883 => "MQTT",
        1900 => "SSDP",
        2049 => "NFS",
        2181 => "ZOOKEEPER",
        2375 | 2376 => "DOCKER",
        3000 => "NEXT/NODE",
        3001 => "DEV-API",
        3306 => "MYSQL",
        3389 => "RDP",
        4000 => "DEV-HTTP",
        4200 => "ANGULAR",
        4321 => "ASTRO",
        5000 => "FLASK/DEV",
        5040 => "CDP-SVC",
        5173 | 5174 => "VITE",
        5353 => "MDNS",
        5355 => "LLMNR",
        5357 => "WSDAPI",
        5432 => "POSTGRES",
        5555 => "ADB/PRISMA",
        5672 => "RABBITMQ",
        5900 => "VNC",
        5985 | 5986 => "WINRM",
        6379 => "REDIS",
        6443 => "K8S-API",
        6463 => "DISCORD-RPC",
        7680 => "WIN-DO",
        8000 => "HTTP-DEV",
        8080 => "HTTP-ALT",
        8081 => "PROXY",
        8443 => "HTTPS-ALT",
        8888 => "JUPYTER",
        9000 => "SONAR/MINIO",
        9090 => "PROMETHEUS",
        9092 => "KAFKA",
        9200 => "ELASTIC",
        9222 | 9229 => "DEVTOOLS",
        11434 => "OLLAMA",
        27017 => "MONGODB",
        50051 => "GRPC",
        _ => "—",
    }
}

/// Masks external/private IPs while keeping loopback & wildcards legible.
pub fn mask_addr(addr: &str, masked: bool) -> String {
    if !masked {
        return addr.to_string();
    }
    match addr {
        "0.0.0.0" | "127.0.0.1" | "::" | "::1" | "*" => addr.to_string(),
        other => {
            if other.contains(':') {
                let head = other.split(':').next().unwrap_or("fe80");
                format!("{}:••••:••••", head)
            } else {
                let octets: Vec<&str> = other.split('.').collect();
                if octets.len() == 4 {
                    format!("{}.•••.•••.{}", octets[0], octets[3])
                } else {
                    "•••.•••".to_string()
                }
            }
        }
    }
}

/// Masks hostnames when Privacy Mask is enabled.
pub fn mask_host(value: &str, masked: bool) -> String {
    if !masked {
        return value.to_string();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= 4 {
        "••••".into()
    } else {
        let head: String = chars.iter().take(2).collect();
        let tail: String = chars.iter().skip(chars.len() - 2).collect();
        format!("{}••••{}", head, tail)
    }
}

/// Formats throughput cleanly in KB/s or MB/s.
pub fn format_rate(kbs: f64) -> String {
    if kbs >= 1024.0 {
        format!("{:.2} MB/s", kbs / 1024.0)
    } else if kbs >= 10.0 {
        format!("{:.1} KB/s", kbs)
    } else {
        format!("{:.2} KB/s", kbs)
    }
}

/// Safely terminates a user-space process by PID (blocks protected kernel PIDs 0 and 4).
pub fn kill_process(pid: u32) -> Result<String, String> {
    if pid == 0 || pid == 4 {
        return Err("PROTECTED SYSTEM PID".to_string());
    }
    if pid == std::process::id() {
        return Err("CANNOT TERMINATE PORTSCOPE".to_string());
    }

    let mut sys = System::new();
    let target = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target]), false);
    if let Some(proc_info) = sys.process(target) {
        let name = proc_info.name().to_string_lossy().to_string();
        if proc_info.kill() {
            return Ok(format!("TERMINATED {} [PID {}]", name, pid));
        }
    }

    // Fallback to Windows taskkill without console window
    let mut cmd = Command::new("taskkill");
    cmd.args(["/F", "/PID", &pid.to_string()]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.output() {
        Ok(out) if out.status.success() => Ok(format!("TERMINATED PID {}", pid)),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err.is_empty() {
                Err(format!("FAILED TO KILL PID {} (ELEVATION NEEDED)", pid))
            } else {
                Err(format!("KILL FAILED · {}", err.lines().next().unwrap_or("")))
            }
        }
        Err(e) => Err(format!("KILL ERROR · {}", e)),
    }
}
