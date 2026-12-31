//! One bounded, cancellable navigation worker. No agent tool, no page API.
use space_browser_native_shell::{
    static_assets::load_user_navigation,
    static_page::{RemoteSnapshot, RequestGate},
};
use tokio::sync::watch;
use winit::event_loop::EventLoopProxy;

#[derive(Clone)]
struct Request {
    id: u64,
    address: String,
}
pub struct FetchResult {
    pub id: u64,
    pub result: Result<RemoteSnapshot, String>,
}
pub struct Worker {
    tx: watch::Sender<Option<Request>>,
    gate: RequestGate,
}
impl Worker {
    pub fn spawn(proxy: EventLoopProxy<FetchResult>) -> Result<Self, String> {
        let (tx, mut rx) = watch::channel::<Option<Request>>(None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Static network runtime unavailable".to_owned())?;
        std::thread::Builder::new()
            .name("static-navigation".into())
            .spawn(move || {
                runtime.block_on(async move {
                    loop {
                        // No unbounded queue: new human requests replace old pending work.
                        let request = rx.borrow_and_update().clone();
                        let Some(r) = request else {
                            if rx.changed().await.is_err() {
                                break;
                            }
                            continue;
                        };
                        let fetch = load_user_navigation(&r.address, r.id);
                        tokio::select! { biased;
                            change=rx.changed()=>{if change.is_err(){break}},
                            result=fetch=>{
                                if proxy.send_event(FetchResult{id:r.id,result}).is_err(){break}
                                if rx.changed().await.is_err(){break}
                            }
                        }
                    }
                })
            })
            .map_err(|_| "Static navigation worker unavailable".to_owned())?;
        Ok(Self {
            tx,
            gate: RequestGate::default(),
        })
    }
    pub fn start(&mut self, address: String) -> Result<(), String> {
        let id = self
            .gate
            .begin()
            .ok_or_else(|| "Request limit reached".to_owned())?;
        if self.tx.send(Some(Request { id, address })).is_err() {
            self.gate.cancel();
            return Err("Static navigation worker stopped".into());
        }
        Ok(())
    }
    pub fn cancel(&mut self) -> bool {
        let was = self.gate.cancel();
        if was {
            let _ = self.tx.send(None);
        }
        was
    }
    pub fn accept(&mut self, id: u64) -> bool {
        self.gate.accept(id)
    }
}
