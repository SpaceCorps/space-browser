//! Explicitly trusted offline interactive fixture. The original Document is its sole committed
//! native DOM; only validated existing text leaves may change, and only after a successful turn.
use super::{
    CallbackId, Cancellation, DocumentKey, Error, Limits, Origin, Realm, ResultValue, encode,
};
use rquickjs::{Array, Ctx, Function, Object, Value as JsValue, function::Func};
use serde_json::{Value, json};
use space_browser::{
    css,
    html::{Document, NodeId, NodeKind, dom::FixtureTextEdit},
};
use std::{
    cell::{Ref, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

const MAX_NODES: usize = 1024;
const MAX_ELEMENTS: usize = 256;
const MAX_SNAPSHOT: usize = 128 * 1024;
const MAX_DOCUMENT: usize = 256 * 1024;
const MAX_TEXT: usize = 4096;

fn projection(doc: &Document) -> Result<(Value, BTreeMap<u32, usize>), Error> {
    if doc.nodes().len() > MAX_NODES || doc.payload_bytes() > MAX_DOCUMENT || !doc.validate_links()
    {
        return Err(Error::DomQuota);
    }
    let mut stack = vec![doc.root()];
    let mut order = BTreeMap::new();
    let mut rows = Vec::new();
    while let Some(id) = stack.pop() {
        let n = doc.node(id).ok_or(Error::DomQuota)?;
        let children: Vec<_> = doc.children(id).collect();
        match &n.kind {
            NodeKind::Element { name, attributes } => {
                if order.len() >= MAX_ELEMENTS {
                    return Err(Error::DomQuota);
                }
                order.insert(id.index(), order.len());
                let attr = attributes
                    .iter()
                    .find(|a| a.name == "id")
                    .map(|a| a.value.as_str())
                    .unwrap_or_default();
                if attr.len() > 256 {
                    return Err(Error::DomQuota);
                }
                rows.push(json!({"node":id.index(),"tag":name.to_ascii_uppercase(),"id":attr,"children":children.iter().map(|n|n.index()).collect::<Vec<_>>(),"editable":doc.fixture_text_child(id).map(|id|id.index())}));
            }
            NodeKind::Text(s) => {
                if s.len() > MAX_TEXT {
                    return Err(Error::DomQuota);
                }
                rows.push(json!({"node":id.index(),"text":s}));
            }
            _ => {}
        }
        stack.extend(children.into_iter().rev());
    }
    let v = Value::Array(rows);
    if serde_json::to_vec(&v).map_err(|_| Error::DomQuota)?.len() > MAX_SNAPSHOT {
        return Err(Error::DomQuota);
    }
    Ok((v, order))
}

/// Separate fixture constructor; never accepted for `Origin::Web` or by navigation. The only
/// JS host bridge is a bounded selector query over this exact document; no network, OS, form,
/// storage, credentials, navigation, timers or permission API. No arbitrary website execution.
pub struct InteractiveFixture {
    realm: Realm,
    document: Rc<RefCell<Document>>,
    drain: CallbackId,
    click: CallbackId,
}
impl InteractiveFixture {
    pub fn new(key: DocumentKey, doc: Document, limits: Limits) -> Result<Self, Error> {
        if !matches!(key.origin(), Origin::Fixture(_)) {
            return Err(Error::Identity);
        }
        let (snapshot, order) = projection(&doc)?;
        let raw = serde_json::to_vec(&snapshot).map_err(|_| Error::DomQuota)?;
        let document = Rc::new(RefCell::new(doc));
        let query_doc = document.clone();
        let mut realm = Realm::empty(key.clone(), limits)?;
        let registrar = realm.callbacks.clone();
        let retained = registrar.clone();
        let (drain, click) = realm.run(&key, move |ctx| {
            ctx.globals()
                .set("__spaceFixtureDocument", ctx.json_parse(raw)?)?;
            ctx.globals().set(
                "__spaceFixtureQuery",
                Func::from(
                    move |ctx: Ctx<'_>, selector: String| -> rquickjs::Result<Option<String>> {
                        registrar
                            .charge(&ctx)
                            .map_err(|_| rquickjs::Error::Unknown)?;
                        // The core basic matcher supports a documented subset. Bound fixture complexity
                        // further so native callback time is bounded independent of interpreter interrupts.
                        if selector.len() > 128
                            || selector
                                .bytes()
                                .filter(|b| matches!(*b, b'>' | b',' | b' '))
                                .count()
                                > 12
                        {
                            return Ok(None);
                        }
                        let d = query_doc
                            .try_borrow()
                            .map_err(|_| rquickjs::Error::Unknown)?;
                        let Some(matches) = css::query_basic(&d, &selector, MAX_ELEMENTS)
                            .map_err(|_| rquickjs::Error::Unknown)?
                        else {
                            return Ok(None);
                        };
                        let mut ids = matches.into_iter().map(|n| n.index()).collect::<Vec<_>>();
                        ids.sort_by_key(|n| order.get(n).copied().unwrap_or(usize::MAX));
                        // A primitive string crosses the callback boundary; captured JSON.parse
                        // builds the actual own element indices without inherited array setters.
                        Ok(Some(
                            serde_json::to_string(&ids).map_err(|_| rquickjs::Error::Unknown)?,
                        ))
                    },
                ),
            )?;
            let bindings: Object = ctx.eval(BOOTSTRAP)?;
            let drain: Function = bindings.get("drain")?;
            let click: Function = bindings.get("click")?;
            Realm::check_host_api_absent(&ctx)?;
            Ok((retained.retain(&ctx, drain)?, retained.retain(&ctx, click)?))
        })?;
        Ok(Self {
            realm,
            document,
            drain,
            click,
        })
    }
    pub fn document(&self) -> Ref<'_, Document> {
        self.document.borrow()
    }
    pub fn cancellation(&self) -> Cancellation {
        self.realm.cancellation()
    }
    pub fn poisoned(&self) -> bool {
        self.realm.poisoned()
    }
    pub fn evaluate(&mut self, key: &DocumentKey, source: &str) -> Result<ResultValue, Error> {
        self.realm.verify(key)?;
        if source.len() > self.realm.limits.source_bytes {
            return Err(Error::SourceQuota);
        }
        self.turn(key, |ctx, _click| {
            let v: JsValue = ctx.eval(source)?;
            Ok(v)
        })
    }
    /// Inject an explicit synthetic fixture event from trusted host test code, not a browser
    /// activation. No default action, bubbling, navigation, form submission or trusted flag.
    pub fn dispatch_click(
        &mut self,
        key: &DocumentKey,
        target: NodeId,
    ) -> Result<ResultValue, Error> {
        self.realm.verify(key)?;
        if !matches!(
            self.document.borrow().node(target).map(|n| &n.kind),
            Some(NodeKind::Element { .. })
        ) {
            return Err(Error::Identity);
        }
        self.turn(key, |_ctx, click| Ok(click.call((target.index(),))?))
    }
    fn turn(
        &mut self,
        key: &DocumentKey,
        work: impl for<'js> FnOnce(Ctx<'js>, Function<'js>) -> Result<JsValue<'js>, Error>,
    ) -> Result<ResultValue, Error> {
        let store = self
            .realm
            .callbacks
            .0
            .try_borrow()
            .map_err(|_| Error::Engine)?;
        let drain = store
            .values
            .get(&self.drain)
            .cloned()
            .ok_or(Error::UnknownCallback)?;
        let click = store
            .values
            .get(&self.click)
            .cloned()
            .ok_or(Error::UnknownCallback)?;
        drop(store);
        let result_limit = self.realm.limits.result_bytes;
        let (result, patches) = self.realm.run(key, |ctx| {
            let v = work(ctx.clone(), click.restore(&ctx)?)?;
            let result = encode(&ctx, v, result_limit)?;
            // The patch channel is typed, not JSON.stringify (which fixture code can override).
            let rows: Array = drain.restore(&ctx)?.call(())?;
            if rows.len() > 64 {
                return Err(Error::DomQuota);
            }
            let mut edits = Vec::with_capacity(rows.len());
            for i in 0..rows.len() {
                let row: Object = rows.get(i)?;
                let index: u32 = row.get("node")?;
                let node = NodeId::from_index(index).ok_or(Error::DomQuota)?;
                let expected: String = row.get("expected")?;
                let replacement: String = row.get("replacement")?;
                edits.push(FixtureTextEdit {
                    node,
                    expected,
                    replacement,
                });
            }
            Ok((result, edits))
        })?;
        let commit = (|| {
            self.realm.verify(key)?;
            self.document
                .try_borrow_mut()
                .map_err(|_| Error::Engine)?
                .apply_fixture_text_edits(&patches)
                .map_err(|_| Error::DomQuota)
        })();
        if let Err(e) = commit {
            self.realm.poisoned = true;
            return Err(e);
        }
        Ok(result)
    }
}

// Captured lexical state; no patch-drain/dispatch/query native function is exposed globally.
// This is an intentionally narrow fixture subset, not the DOM Standard's full event/NodeList API.
const BOOTSTRAP: &str = r#"
(() => {
  'use strict';
  const rows=globalThis.__spaceFixtureDocument, query=globalThis.__spaceFixtureQuery;
  delete globalThis.__spaceFixtureDocument; delete globalThis.__spaceFixtureQuery;
  const nodes=Object.create(null), wrappers=Object.create(null), ids=Object.create(null), listeners=Object.create(null), dirty=Object.create(null);
  const freeze=Object.freeze, keys=Object.keys, own=Object.hasOwn, apply=Reflect.apply, number=Number;
  const create=Object.create, define=Object.defineProperty, parse=JSON.parse;
  const Type=TypeError, Range=RangeError, Syntax=SyntaxError;
  let listenerCount=0, dirtyCount=0;
  // None of the internal stack/list/patch operations invoke mutable iterator, array species,
  // or prototype-index setters. Ordinary fixture arrays still retain their standard prototypes.
  function ownIndex(array,index,value){
    const descriptor=create(null);descriptor.value=value;descriptor.writable=true;
    descriptor.enumerable=true;descriptor.configurable=true;define(array,index,descriptor);
  }
  for(let i=0;i<rows.length;i++){const row=rows[i];nodes[row.node]=row;}
  function readText(node){
    const work=create(null);let count=1,used=0,result='';work[0]=node;
    while(count){
      if(++used>1024)throw new Range('fixture text traversal');
      const at=--count,n=nodes[work[at]];delete work[at];if(!n)continue;
      if(own(n,'text')){result+=n.text; if(result.length>65536)throw new Range('fixture text read quota');}
      else for(let i=n.children.length-1;i>=0;i--)work[count++]=n.children[i];
    }
    return result;
  }
  function setText(row,value){
    if(typeof value!=='string'||value.length>4096||row.editable===null)throw new Type('only existing plain leaf text is editable');
    const n=nodes[row.editable];
    if(!own(dirty,n.node)){if(dirtyCount>=64)throw new Range('fixture edit quota');dirty[n.node]=n.text;dirtyCount++;}
    n.text=value;
  }
  function listFor(node){
    let list=listeners[node];if(!list){list=create(null);list.length=0;listeners[node]=list;}return list;
  }
  function indexOfListener(list,fn){for(let i=0;i<list.length;i++)if(list[i].fn===fn)return i;return -1;}
  for(let i=0;i<rows.length;i++){
    const row=rows[i];if(!own(row,'tag'))continue;
    const element=freeze({
      get id(){return row.id;},get tagName(){return row.tag;},
      get textContent(){return readText(row.node);},set textContent(value){setText(row,value);},
      addEventListener(type,fn){
        if(type!=='click'||typeof fn!=='function'||arguments.length!==2)throw new Type('fixture supports click functions without options');
        const list=listFor(row.node);if(indexOfListener(list,fn)>=0)return;
        if(listenerCount>=64)throw new Range('fixture listener quota');
        const record=create(null);record.fn=fn;record.active=true;list[list.length++]=record;listenerCount++;
      },
      removeEventListener(type,fn){
        if(type!=='click'||typeof fn!=='function'||arguments.length!==2)throw new Type('fixture supports click functions without options');
        const list=listeners[row.node];if(!list)return;const index=indexOfListener(list,fn);
        if(index<0)return;list[index].active=false;
        for(let i=index;i+1<list.length;i++)list[i]=list[i+1];delete list[--list.length];listenerCount--;
      }
    });
    wrappers[row.node]=element;
    if(row.id&&!own(ids,row.id))ids[row.id]=element;
  }
  function queryElements(selector){
    if(typeof selector!=='string')throw new Type('fixture selector must be a string');
    const raw=query(selector);if(raw===null||raw===undefined)throw new Syntax('unsupported fixture selector');
    const found=parse(raw),result=[];
    for(let i=0;i<found.length;i++)ownIndex(result,i,wrappers[found[i]]);
    return freeze(result);
  }
  Object.defineProperty(globalThis,'document',{value:freeze({
    getElementById(id){return typeof id==='string'&&own(ids,id)?ids[id]:null;},
    querySelector(selector){const result=queryElements(selector);return result.length?result[0]:null;},
    querySelectorAll(selector){return queryElements(selector);}
  }),writable:false,configurable:false});
  for(const name of ['Atomics','SharedArrayBuffer','WebAssembly','console','print','loadScript','scriptArgs'])Reflect.deleteProperty(globalThis,name);
  return {
    drain(){
      const patches=[],pending=keys(dirty);
      // Do not iterate with for-of or push: user code may change iterator/prototype behavior.
      for(let i=0;i<pending.length;i++){
        const id=pending[i];ownIndex(patches,i,{node:number(id),expected:dirty[id],replacement:nodes[id].text});delete dirty[id];
      }
      dirtyCount=0;return patches;
    },
    click(id){
      const target=wrappers[id];if(!target)throw new Type('fixture stale target');
      const list=listFor(id),snapshot=create(null),length=list.length;
      for(let i=0;i<length;i++)snapshot[i]=list[i];
      const event=freeze({type:'click',target,currentTarget:target,isTrusted:false,bubbles:false,cancelable:false});
      let count=0;
      for(let i=0;i<length;i++){const record=snapshot[i];if(record.active){apply(record.fn,target,[event]);count++;}}
      return count;
    }
  };
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use space_browser::{
        html::{self, ScanMode},
        layout::{self, DrawKind},
    };
    use std::time::Duration;
    fn key(nav: u64) -> DocumentKey {
        DocumentKey::new(1, nav, Origin::fixture("interactive-local").unwrap()).unwrap()
    }
    fn fixture() -> InteractiveFixture {
        let d=html::parse(b"<main><button id='go' class='action'>Increment</button><p id='out'>Count: 0</p><p class='item'>first</p><p class='item'>second</p><p id='nested'>mixed <b>text</b></p></main>",html::Limits::default(),ScanMode::Auto).unwrap();
        InteractiveFixture::new(
            key(1),
            d,
            Limits {
                turn: Duration::from_millis(500),
                ..Default::default()
            },
        )
        .unwrap()
    }
    fn actual_text(d: &Document) -> String {
        let display = layout::layout(
            d,
            &layout::Unstyled,
            layout::Viewport {
                width: 640,
                height: 480,
            },
            layout::Limits::default(),
        )
        .unwrap();
        display
            .commands()
            .iter()
            .filter_map(|c| match c.kind {
                DrawKind::Text { content, .. } | DrawKind::GradientText { content, .. } => {
                    display.text(content)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    #[test]
    fn real_query_and_click_update_native_display_list() {
        let mut f = fixture();
        let k = key(1);
        assert_eq!(f.evaluate(&k,"[document.querySelector('main > button.action') === document.getElementById('go'), document.querySelectorAll('.item').map(x=>x.textContent), document.querySelector('.missing')]").unwrap(),ResultValue::Json(json!([true,["first","second"],null])));
        f.evaluate(&k,"let count=0; const b=document.querySelector('#go'); const o=document.querySelector('#out'); function advance(event){ if(event.isTrusted || event.target!==b || event.currentTarget!==b) throw Error('bad event'); o.textContent='Count: '+(++count); } b.addEventListener('click',advance); b.addEventListener('click',advance);").unwrap();
        let button = f.document().first_element("button").unwrap();
        assert_eq!(
            f.dispatch_click(&k, button).unwrap(),
            ResultValue::Json(json!(1))
        );
        assert_eq!(
            f.dispatch_click(&k, button).unwrap(),
            ResultValue::Json(json!(1))
        );
        assert!(actual_text(&f.document()).contains("Count: 2"));
        assert!(f.document().validate_links());
        assert_eq!(
            f.evaluate(
                &k,
                "document.querySelector('main').textContent.includes('Count: 2')"
            )
            .unwrap(),
            ResultValue::Json(json!(true))
        );
        f.evaluate(&k, "b.removeEventListener('click',advance)")
            .unwrap();
        assert_eq!(
            f.dispatch_click(&k, button).unwrap(),
            ResultValue::Json(json!(0))
        );
        assert!(actual_text(&f.document()).contains("Count: 2"));
    }
    #[test]
    fn failed_turn_never_commits_partial_text_or_executes_later() {
        let mut f = fixture();
        let k = key(1);
        let before = f.document().clone();
        assert_eq!(
            f.evaluate(
                &k,
                "document.querySelector('#out').textContent='changed'; throw Error('abort')"
            ),
            Err(Error::Script)
        );
        assert_eq!(*f.document(), before);
        assert!(f.poisoned());
        assert_eq!(f.evaluate(&k, "1+1"), Err(Error::Poisoned));
        let mut f = fixture();
        let before = f.document().clone();
        assert_eq!(
            f.evaluate(
                &k,
                "document.querySelector('#out').textContent='changed'; while(true){}"
            ),
            Err(Error::Deadline)
        );
        assert_eq!(*f.document(), before);
    }
    #[test]
    fn stale_identity_no_remote_origin_and_no_host_privileges() {
        let mut f = fixture();
        let k = key(1);
        assert_eq!(
            f.evaluate(
                &key(2),
                "document.querySelector('#out').textContent='wrong'"
            ),
            Err(Error::StaleDocument)
        );
        let web =
            DocumentKey::new(1, 1, Origin::canonical_web("https://example.com").unwrap()).unwrap();
        assert!(matches!(
            InteractiveFixture::new(web, f.document().clone(), Limits::default()),
            Err(Error::Identity)
        ));
        assert_eq!(f.evaluate(&k,"[typeof fetch,typeof require,typeof localStorage,typeof document.cookie,typeof document.createElement,typeof setTimeout,typeof __spaceFixtureQuery,typeof __spaceFixtureDocument,typeof process,typeof XMLHttpRequest]").unwrap(),ResultValue::Json(json!(vec!["undefined";10])));
        assert_eq!(f.evaluate(&k,"try {document.querySelector('#nested').textContent='not a leaf';false}catch(e){e instanceof TypeError}").unwrap(),ResultValue::Json(json!(true)));
        assert_eq!(
            f.evaluate(
                &k,
                "try {document.querySelector('p:hover');false}catch(e){e instanceof SyntaxError}"
            )
            .unwrap(),
            ResultValue::Json(json!(true))
        );
    }
    #[test]
    fn native_edit_is_atomic_and_stale_or_non_text_rejected() {
        let mut d = fixture().document().clone();
        let before = d.clone();
        let p = d.first_element("p").unwrap();
        let leaf = d.fixture_text_child(p).unwrap();
        let edits = [
            FixtureTextEdit {
                node: leaf,
                expected: "Count: 0".into(),
                replacement: "Count: 3".into(),
            },
            FixtureTextEdit {
                node: p,
                expected: "".into(),
                replacement: "bad".into(),
            },
        ];
        assert!(d.apply_fixture_text_edits(&edits).is_err());
        assert_eq!(d, before);
        d.apply_fixture_text_edits(&edits[..1]).unwrap();
        assert_eq!(d.text_content(p).unwrap(), "Count: 3");
        assert!(d.apply_fixture_text_edits(&edits[..1]).is_err());
        assert!(d.validate_links());
    }
    #[test]
    fn pending_jobs_cancellation_and_native_query_budget_do_not_commit() {
        let k = key(1);
        let mut f = fixture();
        let before = f.document().clone();
        assert_eq!(f.evaluate(&k,"document.querySelector('#out').textContent='partial'; Promise.resolve().then(()=>0); 0"),Err(Error::PendingJobs));
        assert_eq!(*f.document(), before);
        assert!(f.poisoned());
        let mut f = fixture();
        let before = f.document().clone();
        f.cancellation().cancel();
        assert_eq!(
            f.evaluate(&k, "document.querySelector('#out').textContent='cancelled'"),
            Err(Error::Cancelled)
        );
        assert_eq!(*f.document(), before);
        let mut f = fixture();
        let before = f.document().clone();
        assert_eq!(f.evaluate(&k,"document.querySelector('#out').textContent='partial'; for(let i=0;i<129;i++)document.querySelector('p');0"),Err(Error::Script));
        assert_eq!(*f.document(), before);
        assert!(f.poisoned());
    }
    #[test]
    fn mutable_array_iterators_numeric_setters_and_species_cannot_drop_commit_or_click() {
        let mut f = fixture();
        let k = key(1);
        f.evaluate(&k,"let out=document.getElementById('out'); let b=document.getElementById('go'); let count=0; b.addEventListener('click',()=>{out.textContent='clicked '+(++count)}); out.textContent='changed'; Array.prototype[Symbol.iterator]=function*(){}; 0").unwrap();
        assert!(actual_text(&f.document()).contains("changed"));
        assert_eq!(
            f.evaluate(&k, "out.textContent").unwrap(),
            ResultValue::Json(json!("changed"))
        );
        // Both result arrays and the native query callback must exclusively create own indices.
        f.evaluate(&k,"Object.defineProperty(Array.prototype,'0',{configurable:true,get(){throw Error('inherited index')},set(){throw Error('inherited index')}}); Object.defineProperty(Array,Symbol.species,{configurable:true,get(){throw Error('species')}}); out.textContent='again'; 0").unwrap();
        assert!(actual_text(&f.document()).contains("again"));
        assert_eq!(
            f.evaluate(&k, "document.querySelector('#out').textContent")
                .unwrap(),
            ResultValue::Json(json!("again"))
        );
        assert_eq!(
            f.evaluate(&k, "document.querySelector('.missing')===null")
                .unwrap(),
            ResultValue::Json(json!(true))
        );
        let button = f.document().first_element("button").unwrap();
        assert_eq!(
            f.dispatch_click(&k, button).unwrap(),
            ResultValue::Json(json!(1))
        );
        assert!(actual_text(&f.document()).contains("clicked 1"));
    }
    #[test]
    fn patch_channel_is_not_script_json_and_event_errors_abort_atomically() {
        let mut f = fixture();
        let k = key(1);
        f.evaluate(&k,"Array.prototype.toJSON=()=>[]; Array.prototype.push=()=>{throw Error('replaced')}; document.querySelector('#out').textContent='committed'; 0").unwrap();
        assert!(actual_text(&f.document()).contains("committed"));
        f.evaluate(&k,"document.querySelector('#go').addEventListener('click',()=>{document.querySelector('#out').textContent='partial';throw Error('abort')})").unwrap();
        let before = f.document().clone();
        let button = before.first_element("button").unwrap();
        assert_eq!(f.dispatch_click(&k, button), Err(Error::Script));
        assert_eq!(*f.document(), before);
    }
    #[test]
    fn literal_markup_stays_text_and_utf8_limit_is_host_verified() {
        let mut f = fixture();
        let k = key(1);
        let before = f.document().clone();
        assert_eq!(
            f.evaluate(
                &k,
                "document.querySelector('#out').textContent='é'.repeat(4096); 0"
            ),
            Err(Error::DomQuota)
        );
        assert_eq!(*f.document(), before);
        assert!(f.poisoned());
        let mut f = fixture();
        f.evaluate(
            &k,
            "document.querySelector('#out').textContent='<script>never</script>'",
        )
        .unwrap();
        assert!(f.document().first_element("script").is_none());
        assert_eq!(
            f.document()
                .text_content(f.document().first_element("p").unwrap())
                .unwrap(),
            "<script>never</script>"
        );
    }
}
