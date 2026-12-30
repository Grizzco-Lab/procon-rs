//! USB proxy between the Pro Controller and the Switch, on the Raspberry Pi
//!
//! Resets the controller, presents itself to the Switch as a wired Pro
//! Controller (a USB gadget) and forwards reports both ways, streaming each
//! input report to the capture host and applying the actions replayed to it
//! (see the `procon-core` crate for the frames, the link and the replay format).

mod bluetooth;
mod config;
mod device;
mod gadget;
mod link;
mod priority;
mod pro2;
mod proxy;
mod register;
mod wake;
mod waker;

use anyhow::Context;
use clap::Parser;
use config::Config;
use gadget::ProConGadget;
use priority::set_high_priority;
use procon_core::dump::{AsyncDumper, MultiDumper};
use procon_core::recorder::Recorder;
use procon_core::replay::Replay;
use procon_core::stream::FrameStreamer;
use proxy::Proxy;
use waker::Waker;

/// Nintendo Switch Pro Controller HID Proxy
#[derive(Parser)]
#[command(name = "procon-proxy")]
#[command(about = "A HID proxy for Nintendo Switch Pro Controller")]
struct Args {
    /// Path to configuration file
    #[arg(short, long, default_value = "proxy.toml")]
    config: String,
    /// First introduce this machine to the Switch 2 on the USB port, which must
    /// be awake, so it can wake it from then on; needed once
    #[arg(long, conflicts_with = "wake")]
    register: bool,
    /// Wake the sleeping Switch 2 this machine was introduced to, and exit; a
    /// proxy may be running
    #[arg(long)]
    wake: bool,
}

/// Initialize logging system with configured level
fn init_log(level: &str) -> anyhow::Result<()> {
    let log_level = match level.to_lowercase().as_str() {
        "error" => log::LevelFilter::Error,
        "warn" => log::LevelFilter::Warn,
        "info" => log::LevelFilter::Info,
        "debug" => log::LevelFilter::Debug,
        "trace" => log::LevelFilter::Trace,
        _ => {
            eprintln!("Warning: Invalid log level '{}', using 'info'", level);
            log::LevelFilter::Info
        }
    };

    env_logger::builder()
        .filter_level(log_level)
        .format_source_path(true)
        .init();

    Ok(())
}

fn main() -> anyhow::Result<()> {
    // Parse command line arguments
    let args = Args::parse();

    // Load configuration from specified file
    let config = Config::load_from_file(&args.config)?;
    config.validate()?;

    // Initialize logging with configured level
    init_log(&config.logging.level)?;

    // Wakes the console: on Home, on the replay port, or once from here
    let waker = Waker::new(&args.config);
    if args.wake {
        return waker.wake();
    }

    log::info!("ProCon Proxy starting...");
    log::debug!("Configuration loaded: {:#?}", config);

    // Set high priority for main proxy thread
    set_high_priority(config.performance.enable_cpu_affinity);

    // Create multi-dumper for async processing
    let mut multi_dumper = MultiDumper::new();

    // Stream frames to Grizzco Lab, which records them with the video
    multi_dumper.add_dumper(Box::new(FrameStreamer::listen(config.stream.port)?));

    // Optional local backup: one session from launch until exit
    if config.dump.autostart {
        let recorder = Recorder::new(config.dump.prefix.as_str());
        recorder.start("")?;
        multi_dumper.add_dumper(Box::new(recorder));
    }

    // Wrap in async dumper - this will run dumping in a separate thread
    let async_dumper = AsyncDumper::new(Box::new(multi_dumper));

    // Create and initialize proxy
    // Model or file actions sent here replace the controller's while connected
    let replay = {
        let waker = waker.clone();
        Replay::listen_waking(config.replay.port, move |wake| waker.asked(wake))?
    };

    // Only now that the ports are ours: another proxy would lose its gadget
    if args.register
        && let Err(e) = register::register(&waker)
    {
        log::error!("Not registered with the Switch: {:#}", e);
    }

    // A controller left idle may have connected to the console over Bluetooth;
    // a reset drops that, so the handshake that follows goes over USB
    log::info!("Resetting the Pro Controller so it talks over USB");
    if let Err(e) = device::reset() {
        log::warn!("Could not reset the Pro Controller: {:#}", e);
    }

    if !config.proxy.console {
        log::info!("No console: the controller is only read and streamed");
        let mut usb_gadget = ProConGadget::new();
        usb_gadget.remove_leftovers();
        return proxy::stream_only(Box::new(async_dumper), replay);
    }

    // Setup USB gadget programmatically
    let mut usb_gadget = ProConGadget::new();
    let hid_device_path = usb_gadget
        .setup()
        .context("Failed to setup USB gadget - ensure you have root privileges")?;
    log::info!("USB gadget configured at: {}", hid_device_path);

    let mut proxy = Proxy::new(
        Box::new(async_dumper),
        replay,
        usb_gadget.remote_wakeup(),
        waker,
        &hid_device_path,
        config.proxy,
    )?;

    log::info!("Starting proxy with async dumping (threads inherit the real-time priority)");

    // Start proxy main loop (runs at high priority)
    let result = proxy.start();

    // Cleanup USB gadget before exit
    usb_gadget.cleanup();

    result?;
    Ok(())
}
