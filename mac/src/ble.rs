//! Finds the watch, keeps the connection open and sends the latest screen.

use crate::power::Nap;
use crate::state::Screen;
use anyhow::{Context, Result, bail};
use btleplug::api::{
    Central, CentralEvent, CentralState, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const SERVICE: Uuid = Uuid::from_u128(0x7a1c0001_5d0e_4c7b_9b1a_3f6e2d8c4a10);
const STATUS: Uuid = Uuid::from_u128(0x7a1c0002_5d0e_4c7b_9b1a_3f6e2d8c4a10);
const RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(20);
const ANNOUNCED: Duration = Duration::from_secs(15);
// The first write can wait for you to accept the pairing on both screens.
const FIRST_WRITE: Duration = Duration::from_secs(60);
const WRITE: Duration = Duration::from_secs(10);
/// Claude Code changes state several times a second. Waiting a little keeps the radio of the watch asleep.
const SETTLE: Duration = Duration::from_secs(2);
/// Each write wakes the watch, even with its screen off. Thinking and working alternate all day, so they wait longer.
const LULL: Duration = Duration::from_secs(10);
/// macOS ends a scan when the Mac sleeps and tells nobody, so a search starts again after this time.
const RESCAN: Duration = Duration::from_secs(60);
/// Tells the watch that the Mac goes to sleep. It turns its Bluetooth off until you wake its screen.
const GOOD_NIGHT: [u8; 1] = [0];
const NIGHT_WRITE: Duration = Duration::from_secs(2);

/// True while the watch listens, so the Mac does not wait for it before sleeping when it is gone.
pub static LINKED: AtomicBool = AtomicBool::new(false);

pub async fn run(screens: watch::Sender<Screen>, mut naps: mpsc::Receiver<Nap>) -> Result<()> {
    let manager = Manager::new().await?;
    let adapter = manager.adapters().await?.into_iter().next().context("no Bluetooth adapter")?;
    let mut wait = RETRY;
    loop {
        if let Err(error) = session(&adapter, &screens, &mut naps, &mut wait).await {
            eprintln!("watch: {error:#}");
        }
        sleep(wait).await;
        // Without a pairing, each try wakes the watch and asks you again. A successful write resets this.
        wait = (wait * 2).min(LONGEST_RETRY);
    }
}

async fn session(
    adapter: &Adapter,
    screens: &watch::Sender<Screen>,
    naps: &mut mpsc::Receiver<Nap>,
    wait: &mut Duration,
) -> Result<()> {
    let watch = find(adapter).await?;
    // After the search, or an old "Bluetooth is off" would end the new connection.
    let mut events = adapter.events().await?;
    timeout(CONNECT, watch.connect()).await.context("connection timed out")??;
    let result = talk(&watch, &mut events, screens, naps, wait).await;
    LINKED.store(false, Ordering::Release);
    let _ = timeout(CONNECT, watch.disconnect()).await;
    result
}

async fn find(adapter: &Adapter) -> Result<Peripheral> {
    let mut events = adapter.events().await?;
    let filter = ScanFilter { services: vec![SERVICE] };
    adapter.start_scan(filter.clone()).await.context("cannot scan")?;
    println!("looking for the watch");
    let found = loop {
        let Ok(event) = timeout(RESCAN, events.next()).await else {
            adapter.stop_scan().await?;
            adapter.start_scan(filter.clone()).await.context("cannot scan")?;
            continue;
        };
        match event.context("Bluetooth stopped")? {
            CentralEvent::DeviceDiscovered(id) | CentralEvent::DeviceUpdated(id) | CentralEvent::ServicesAdvertisement { id, .. } => {
                let device = adapter.peripheral(&id).await?;
                if device.properties().await?.is_some_and(|p| p.services.contains(&SERVICE)) {
                    break device;
                }
            }
            // Turning Bluetooth off ends the scan, and macOS does not start it again.
            CentralEvent::StateUpdate(CentralState::PoweredOn) => {
                adapter.start_scan(filter.clone()).await.context("cannot scan")?;
            }
            _ => {}
        }
    };
    adapter.stop_scan().await?;
    Ok(found)
}

async fn talk(
    watch: &Peripheral,
    events: &mut (impl StreamExt<Item = CentralEvent> + Unpin),
    screens: &watch::Sender<Screen>,
    naps: &mut mpsc::Receiver<Nap>,
    wait: &mut Duration,
) -> Result<()> {
    let mut status = first_discovery(watch, events).await?;
    let mut changes = screens.subscribe();
    let mut last = send(watch, &status, screens, FIRST_WRITE).await?;
    *wait = RETRY;
    println!("connected");
    // A nap left from a sleep without the watch is old news.
    while naps.try_recv().is_ok() {}
    LINKED.store(true, Ordering::Release);
    loop {
        tokio::select! {
            changed = changes.changed() => {
                changed?;
                let settled = async {
                    let _ = timeout(LULL, changes.wait_for(|s| s.is_news(&last))).await;
                    // A buzz goes out at once.
                    let _ = timeout(SETTLE, changes.wait_for(|s| s.buzzes > 0)).await;
                };
                tokio::select! {
                    _ = settled => {}
                    Some(nap) = naps.recv() => {
                        good_night(watch, &status, nap).await;
                        continue;
                    }
                }
                let screen = changes.borrow_and_update().clone();
                if screen.buzzes > 0 || screen.lines != last.lines {
                    last = send(watch, &status, screens, WRITE).await?;
                }
            }
            Some(nap) = naps.recv() => good_night(watch, &status, nap).await,
            event = events.next() => match event.context("Bluetooth stopped")? {
                CentralEvent::DeviceDisconnected(id) if id == watch.id() => bail!("disconnected"),
                CentralEvent::StateUpdate(state) if state != CentralState::PoweredOn => bail!("Bluetooth stopped"),
                // The watch app has restarted and shows nothing, so it needs the state again.
                CentralEvent::DeviceServicesModified(id) if id == watch.id() => {
                    status = discover(watch).await?;
                    last = send(watch, &status, screens, WRITE).await?;
                }
                _ => {}
            },
        }
    }
}

async fn good_night(watch: &Peripheral, status: &Characteristic, nap: Nap) {
    let Some(left) = nap.until.checked_duration_since(Instant::now()) else {
        return;
    };
    let _ = timeout(left.min(NIGHT_WRITE), watch.write(status, &GOOD_NIGHT, WriteType::WithResponse)).await;
    let _ = nap.done.send(());
}

/// macOS can remember that the service was gone during an update. The watch then announces it again after a few seconds.
async fn first_discovery(
    watch: &Peripheral,
    events: &mut (impl StreamExt<Item = CentralEvent> + Unpin),
) -> Result<Characteristic> {
    let missing = match discover(watch).await {
        Ok(status) => return Ok(status),
        Err(error) => error,
    };
    let announced = async {
        while let Some(event) = events.next().await {
            match event {
                CentralEvent::DeviceServicesModified(id) if id == watch.id() => {
                    if let Ok(status) = discover(watch).await {
                        return Some(status);
                    }
                }
                CentralEvent::DeviceDisconnected(id) if id == watch.id() => return None,
                _ => {}
            }
        }
        None
    };
    timeout(ANNOUNCED, announced).await.ok().flatten().ok_or(missing)
}

async fn discover(watch: &Peripheral) -> Result<Characteristic> {
    timeout(CONNECT, watch.discover_services()).await.context("discovery timed out")??;
    watch.characteristics().into_iter().find(|c| c.uuid == STATUS).context("the watch app is stopped or too old")
}

/// Sends the latest screen and returns it. Its buzz leaves the channel, and comes back only if the write fails.
async fn send(watch: &Peripheral, status: &Characteristic, screens: &watch::Sender<Screen>, limit: Duration) -> Result<Screen> {
    let mut screen = Screen::default();
    screens.send_if_modified(|s| {
        screen = s.clone();
        s.buzzes = 0;
        false
    });
    let written = timeout(limit, watch.write(status, &screen.encode(Instant::now()), WriteType::WithResponse)).await;
    if !matches!(written, Ok(Ok(()))) {
        screens.send_if_modified(|s| {
            s.buzzes = s.buzzes.max(screen.buzzes);
            false
        });
    }
    written.context("write timed out")??;
    Ok(screen)
}
