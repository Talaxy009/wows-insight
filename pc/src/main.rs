//! WoWs Insight 对局 bridge —— 终端程序。
//!
//! 只做四件事：找对局文件 → 监听 → 转发（HTTP 长轮询）→ 告诉用户怎么配对。
//! 不解析对局内容、不查战绩、不读进程内存。

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::SystemTime;

use wows_insight_bridge::hostinfo::HostCandidate;
use wows_insight_bridge::{
    arena, cli, config, demo, engine_config, gamepath, hostinfo, hub::Hub, mdns, process, realm,
    server, token, watcher, PROTOCOL, VERSION,
};

/// 运行模式。
enum Mode {
    /// `--demo`：临时目录里的对局样本。
    Demo { dir: PathBuf },
    /// `--arena-file`：任意路径。
    ArenaFile(PathBuf),
    /// 游戏目录（`replays/` 下递归找）。
    Game { dir: PathBuf },
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match cli::parse(&args) {
        Ok(cli::Parsed::Help) => {
            print!("{}", cli::help_text());
            return ExitCode::SUCCESS;
        }
        Ok(cli::Parsed::Version) => {
            println!("{}", cli::version_text());
            return ExitCode::SUCCESS;
        }
        Ok(cli::Parsed::Run(options)) => options,
        Err(err) => {
            eprintln!("{err}\n\n{}", cli::help_text());
            return ExitCode::from(2);
        }
    };

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("无法启动运行时：{err}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(run(options))
}

async fn run(options: cli::Options) -> ExitCode {
    // 1. 配置与配对密钥。
    let Some(config_path) = config::config_path_from_env() else {
        eprintln!("无法确定配置目录（Windows 需要 %APPDATA%，其他系统需要 $HOME）。");
        return ExitCode::FAILURE;
    };
    let mut config = match config::load(&config_path) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("[bridge] {message}（按空配置继续）");
            config::Config::default()
        }
    };
    let token = match ensure_token(&config_path, &mut config, options.reset_token) {
        Ok(token) => token,
        Err(message) => {
            eprintln!("[bridge] {message}");
            return ExitCode::FAILURE;
        }
    };

    let name = hostinfo::host_label();
    let hub = Hub::new();

    // 2. 决定监听哪里。
    let mode = match resolve_mode(&options, &config_path, &mut config) {
        Ok(mode) => mode,
        Err(message) => {
            eprintln!("[bridge] {message}");
            return ExitCode::FAILURE;
        }
    };

    // 3. 监听器（游戏模式下顺带轮询游戏进程与区服）。
    let source = match &mode {
        Mode::Demo { dir } => watcher::ArenaSource::File(dir.join(arena::ARENA_FILE_NAME)),
        Mode::ArenaFile(path) => watcher::ArenaSource::File(path.clone()),
        Mode::Game { dir } => gamepath::arena_source(dir),
    };
    let mut watcher_options = watcher::WatcherOptions::new(source.clone());
    match &mode {
        Mode::Game { dir } => {
            let dir = dir.clone();
            let initial_realm = report_realm(&dir, &hub);
            hub.set_game_running(process::game_running());
            let mut ticks: u32 = 0;
            watcher_options.on_poll = Some(Box::new(move |hub: &Arc<Hub>| {
                hub.set_game_running(process::game_running());
                // 区服很少变：每 6 次轮询（约 30 秒）重新读一次。
                ticks = ticks.wrapping_add(1);
                if ticks.is_multiple_of(6) {
                    let realm = realm::detect_realm(&dir);
                    if realm != initial_realm {
                        eprintln!("[bridge] 区服变为 {realm:?}");
                    }
                    hub.set_realm(realm);
                }
            }));
        }
        // `--arena-file` 没有游戏目录（所以 realm 是 null），但游戏进程照样要报：
        // 手机端靠 gameRunning 区分「当前对局」与「上一局残留」。
        Mode::ArenaFile(_) => {
            hub.set_game_running(process::game_running());
            watcher_options.on_poll = Some(Box::new(|hub: &Arc<Hub>| {
                hub.set_game_running(process::game_running());
            }));
        }
        // `--demo` 的 gameRunning 由 demo 任务按时间线模拟，不要覆盖它。
        Mode::Demo { .. } => {}
    }
    let watcher_handle = match watcher::start(Arc::clone(&hub), watcher_options) {
        Ok(handle) => handle,
        Err(err) => {
            eprintln!("[bridge] 启动文件监听失败：{err}");
            return ExitCode::FAILURE;
        }
    };

    // 4. 端口：默认 47605，被占用回退随机端口。
    let (listener, port) = match server::bind_listener(options.port).await {
        Ok(bound) => bound,
        Err(err) => {
            eprintln!("[bridge] 无法监听端口：{err}");
            return ExitCode::FAILURE;
        }
    };
    if port != options.port {
        println!("[bridge] 端口 {} 被占用，改用 {port}。", options.port);
    }

    // 5. demo 写入任务。
    let demo_task = match &mode {
        Mode::Demo { dir } => Some(tokio::spawn(demo::run(dir.clone(), Arc::clone(&hub)))),
        _ => None,
    };

    // 6. mDNS 广播（TXT 不放密钥）。
    let advertiser = if options.no_mdns {
        None
    } else {
        match mdns::advertise(&name, port) {
            Ok(advertiser) => {
                println!(
                    "mDNS：{}  实例名 {name}（TXT 只有 proto / name，不含密钥）",
                    mdns::SERVICE_TYPE
                );
                Some(advertiser)
            }
            Err(err) => {
                eprintln!("[bridge] mDNS 广播失败（不影响手动配对）：{err}");
                None
            }
        }
    };

    // 7. 配对信息：地址与 4 位配对密钥。
    println!("[bridge] 对局文件来源：{}", source.describe());
    print_pairing(
        &name,
        port,
        &token,
        &config_path,
        &hostinfo::local_candidates(),
    );

    // 8. 服务。
    let app = server::router(server::ServerConfig::new(token, name, Arc::clone(&hub)));
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let result = server::serve_until_shutdown(listener, app, shutdown).await;

    // 9. 收尾。
    if let Some(advertiser) = advertiser {
        advertiser.shutdown();
    }
    if let Some(task) = demo_task {
        task.abort();
    }
    watcher_handle.stop();
    if let Mode::Demo { dir } = &mode {
        demo::cleanup_demo_dir(dir);
    }
    println!("[bridge] 已退出。");

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[bridge] 服务出错：{err}");
            ExitCode::FAILURE
        }
    }
}

/// 保证配置里有一个合法的 4 位配对密钥；`reset` 或密钥不合法时重新生成并保存。
fn ensure_token(path: &Path, config: &mut config::Config, reset: bool) -> Result<String, String> {
    let stored = config.token.clone();
    let has_valid_token = stored.as_deref().is_some_and(token::looks_like_token);
    if !reset && has_valid_token {
        return Ok(stored.unwrap_or_default());
    }

    let fresh = token::generate_token().map_err(|err| format!("无法生成配对密钥：{err}"))?;
    config.token = Some(fresh.clone());
    config::save(path, config).map_err(|err| format!("无法保存 {}：{err}", path.display()))?;
    if reset {
        println!("[bridge] 已重置配对密钥并保存到 {}", path.display());
    } else if stored.is_some() {
        println!(
            "[bridge] 配置里的密钥不是 4 位数字（可能是旧版本的令牌），已重新生成并保存到 {}",
            path.display()
        );
    } else {
        println!(
            "[bridge] 首次运行：已生成配对密钥并保存到 {}",
            path.display()
        );
    }
    Ok(fresh)
}

/// 决定运行模式；游戏模式下顺带处理录像开关。
fn resolve_mode(
    options: &cli::Options,
    config_path: &Path,
    config: &mut config::Config,
) -> Result<Mode, String> {
    if options.demo {
        let dir = demo::demo_dir().map_err(|err| format!("无法创建临时目录：{err}"))?;
        println!("[bridge] demo 模式：样本写在 {}", dir.display());
        return Ok(Mode::Demo { dir });
    }
    if let Some(path) = &options.arena_file {
        return Ok(Mode::ArenaFile(path.clone()));
    }

    let discovered = gamepath::discover_candidates();
    let mut resolution = gamepath::resolve_game_dir(
        options.game_dir.as_deref(),
        config.game_dir.as_deref(),
        &discovered,
    );
    if resolution == gamepath::Resolution::NeedsUserInput {
        match gamepath::prompt_for_game_dir() {
            Some(path) => {
                config.game_dir = Some(path.clone());
                config::save(config_path, config)
                    .map_err(|err| format!("无法保存 {}：{err}", config_path.display()))?;
                println!("[bridge] 已保存游戏目录到 {}", config_path.display());
                resolution = gamepath::Resolution::Cli(path);
            }
            None => {
                return Err(
                    "没有找到游戏目录。请用 --game-dir <path> 指定，或用 --arena-file / --demo 联调。"
                        .to_string(),
                );
            }
        }
    }

    let Some(dir) = resolution.path().map(Path::to_path_buf) else {
        return Err("没有可用的游戏目录。".to_string());
    };
    let origin = match resolution {
        gamepath::Resolution::Cli(_) => "命令行",
        gamepath::Resolution::Saved(_) => "已保存配置",
        _ => "自动扫描",
    };
    println!("[bridge] 游戏目录（{origin}）：{}", dir.display());
    if !gamepath::looks_like_game_dir(&dir) {
        eprintln!(
            "[bridge] 提示：{} 里没有 preferences.xml / game_info.xml / bin+replays，可能不是游戏目录。",
            dir.display()
        );
    }

    handle_replay_switch(&dir, options.enable_replay)?;
    Ok(Mode::Game { dir })
}

/// 录像开关：平时只提示；`--enable-replay` 时才备份并改写。
fn handle_replay_switch(game_dir: &Path, enable: bool) -> Result<(), String> {
    let setting = engine_config::check_replay_setting(game_dir);

    if !enable {
        if setting.needs_hint() {
            println!("[bridge] 提示：{}。", setting.describe());
            println!("         tempArenaInfo.json 依赖录像功能；官方文档的做法是在");
            println!(
                "         bin\\<版本>\\res\\engine_config.xml 的 </replays> 之前写 <isEnabled>true</isEnabled>，"
            );
            println!(
                "         或退出游戏后用 --enable-replay 自动开启（会先备份 engine_config.xml）。"
            );
        }
        return Ok(());
    }

    match process::try_game_running() {
        Some(false) => {}
        Some(true) => {
            return Err(
                "游戏正在运行，不能改 engine_config.xml（它可能在退出时被覆盖）。请先退出游戏。"
                    .to_string(),
            );
        }
        // 判断不了就当作在运行：宁可不改，也不要在游戏运行时改。
        None => {
            return Err(
                "读不到进程列表，无法确认游戏是否在运行，没有改 engine_config.xml。".to_string(),
            );
        }
    }
    let Some(config) = engine_config::find_engine_config(game_dir) else {
        return Err(format!(
            "{} 下没有 bin\\<版本>\\res\\engine_config.xml，无法开启录像；请按官方文档手动修改。",
            game_dir.display()
        ));
    };
    match engine_config::enable_replay_file(&config, SystemTime::now()) {
        Ok(engine_config::EnableOutcome::AlreadyEnabled) => {
            println!("[bridge] 录像开关本来就是开的，没有改动任何文件。");
            Ok(())
        }
        Ok(engine_config::EnableOutcome::Changed { backup }) => {
            println!("[bridge] 已开启录像；原文件备份在 {}", backup.display());
            Ok(())
        }
        Err(err) => Err(format!("开启录像失败：{err}")),
    }
}

/// 打印 `preferences.xml` 里的区服字段并把区服写进状态（认不出来时是 `None`）。
fn report_realm(game_dir: &Path, hub: &Arc<Hub>) -> Option<String> {
    let detected = realm::detect_realm(game_dir);
    match realm::read_realm_fields(game_dir) {
        Some(fields) => {
            let show =
                |value: &Option<String>| value.clone().unwrap_or_else(|| "（无）".to_string());
            println!(
                "[bridge] preferences.xml：active_server = {}，currentRealm = {}",
                show(&fields.active_server),
                show(&fields.current_realm)
            );
            match &detected {
                Some(realm) => println!("         区服：{realm}"),
                None => println!("         认不出区服，realm 报告为 null（手机端让你手选）。"),
            }
        }
        None => println!("[bridge] 读不到 preferences.xml，realm 报告为 null。"),
    }
    hub.set_realm(detected.clone());
    detected
}

/// 打印监听地址与 4 位配对密钥（手机端手动输入它来配对）。
fn print_pairing(
    name: &str,
    port: u16,
    key: &str,
    config_path: &Path,
    candidates: &[HostCandidate],
) {
    // 服务只绑定 IPv4，IPv6 地址列出来手机端也连不上。
    let hosts: Vec<&HostCandidate> = candidates
        .iter()
        .filter(|candidate| candidate.ip.is_ipv4())
        .collect();

    println!();
    println!("== WoWs Insight 对局 bridge {VERSION}（协议 v{PROTOCOL}）==");
    println!("主机名：{name}");
    println!("监听端口：{port}（绑定 0.0.0.0，只接受私网来源；本机回环也放行）");
    if hosts.is_empty() {
        println!("没有找到私网 IPv4 地址：手机端可能连不上，请确认电脑和手机在同一个局域网。");
    } else {
        println!("手机端可尝试的地址（多网卡时逐个试）：");
        for candidate in hosts {
            println!(
                "  http://{}:{port}    ({})",
                candidate.ip, candidate.interface
            );
        }
    }

    println!();
    println!("配对密钥：{key}");
    println!("  手机「对局」页 →「连接电脑」→ 选中这台电脑（或手动填上面的地址和端口），输入这 4 位数字。");
    println!(
        "  密钥保存在 {}；用 --reset-token 重新生成（已配对的手机需要重新配对）。",
        config_path.display()
    );

    if cfg!(windows) {
        println!();
        println!("防火墙：首次运行时 Windows 会弹出「允许访问」，请勾选「专用网络」并允许。");
        println!("        不需要管理员权限，也不要用 netsh。");
    }
    println!();
    println!("按 Ctrl+C 退出。");
}
