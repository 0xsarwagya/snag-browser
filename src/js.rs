use std::cell::RefCell;
use std::io::{self, Write};
use std::mem;
use std::os::raw::c_void;
use std::ptr;
use std::slice;

use dom::{self, Node};
use html;
use layout::Page;
use net::Response;
use url::Url;

const PRELUDE: &'static str = include_str!("dom.js");
const WEB_APIS: &'static str = include_str!("web.js");
const SCRIPT_TIME_LIMIT_SECONDS: f64 = 5.0;

type JSContextRef = *const c_void;
type JSObjectRef = *const c_void;
type JSValueRef = *const c_void;
type JSStringRef = *const c_void;
type JSCallback = extern "C" fn(JSContextRef, JSObjectRef, JSObjectRef, usize, *const JSValueRef, *mut JSValueRef)
                                -> JSValueRef;

#[repr(C)]
struct ClassDefinition {
    version: i32,
    attributes: u32,
    names_and_callbacks: [*const c_void; 15],
}

#[link(name = "JavaScriptCore", kind = "framework")]
extern "C" {
    fn JSGlobalContextCreate(global_class: *const c_void) -> JSContextRef;
    fn JSClassCreate(definition: *const ClassDefinition) -> *const c_void;
    fn JSClassRelease(class: *const c_void);
    fn JSObjectGetPrivate(object: JSObjectRef) -> *const c_void;
    fn JSObjectSetPrivate(object: JSObjectRef, data: *const c_void) -> bool;
    fn JSGlobalContextRelease(context: JSContextRef);
    fn JSContextGetGlobalObject(context: JSContextRef) -> JSObjectRef;
    fn JSContextGetGroup(context: JSContextRef) -> *const c_void;
    fn JSContextGroupSetExecutionTimeLimit(group: *const c_void,
                                           limit: f64,
                                           should_terminate: extern "C" fn(JSContextRef, *const c_void) -> bool,
                                           callback_context: *const c_void);
    fn JSStringCreateWithCharacters(characters: *const u16, length: usize) -> JSStringRef;
    fn JSStringGetLength(string: JSStringRef) -> usize;
    fn JSStringGetCharactersPtr(string: JSStringRef) -> *const u16;
    fn JSStringRelease(string: JSStringRef);
    fn JSEvaluateScript(context: JSContextRef,
                        script: JSStringRef,
                        this_object: JSObjectRef,
                        source_url: JSStringRef,
                        starting_line: i32,
                        exception: *mut JSValueRef)
                        -> JSValueRef;
    fn JSValueToStringCopy(context: JSContextRef, value: JSValueRef, exception: *mut JSValueRef) -> JSStringRef;
    fn JSValueMakeUndefined(context: JSContextRef) -> JSValueRef;
    fn JSValueMakeString(context: JSContextRef, string: JSStringRef) -> JSValueRef;
    fn JSObjectMakeFunctionWithCallback(context: JSContextRef, name: JSStringRef, callback: JSCallback) -> JSObjectRef;
    fn JSObjectSetProperty(context: JSContextRef,
                           object: JSObjectRef,
                           name: JSStringRef,
                           value: JSValueRef,
                           attributes: u32,
                           exception: *mut JSValueRef);
}

pub struct QueuedScript {
    pub id: usize,
    pub source: Option<String>,
    pub text: String,
}

pub struct HttpRequest {
    pub id: usize,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

pub struct HistoryEntry {
    pub url: String,
    pub is_replacement: bool,
}

pub struct Navigation {
    pub url: String,
    pub post_body: Option<String>,
}

#[derive(Default)]
struct Host {
    scripts: Vec<QueuedScript>,
    requests: Vec<HttpRequest>,
    navigation: Option<Navigation>,
    history_entry: Option<HistoryEntry>,
    traversal: Option<i32>,
    scroll_request: Option<f32>,
}

pub struct Runtime {
    context: JSContextRef,
    host: Box<RefCell<Host>>,
}

impl Runtime {
    pub fn new() -> Runtime {
        let runtime = Runtime {
            context: unsafe { create_context_with_host_slot() },
            host: Box::new(RefCell::new(Host::default())),
        };
        unsafe {
            JSObjectSetPrivate(JSContextGetGlobalObject(runtime.context),
                               &*runtime.host as *const RefCell<Host> as *const c_void);
            JSContextGroupSetExecutionTimeLimit(JSContextGetGroup(runtime.context),
                                                SCRIPT_TIME_LIMIT_SECONDS,
                                                stop_script,
                                                ptr::null());
        }
        runtime.define("__snagLog", log);
        runtime.define("__snagParseHtml", parse_html);
        runtime.define("__snagQueueScript", queue_script);
        runtime.define("__snagNavigate", navigate);
        runtime.define("__snagSubmit", submit);
        runtime.define("__snagRequest", request);
        runtime.define("__snagPushUrl", push_url);
        runtime.define("__snagTraverse", traverse);
        runtime.define("__snagScrollTo", scroll_to);
        runtime.report(runtime.evaluate(PRELUDE, "snag:prelude"));
        runtime.report(runtime.evaluate(WEB_APIS, "snag:web"));
        runtime
    }

    pub fn load(&self, document: &Node, url: &Url) {
        let source = format!("__snag.load({}, {})", document.to_json(), dom::json_string(&url.to_string()));
        self.report(self.evaluate(&source, "snag:load"));
    }

    pub fn run(&self, source: &str, source_url: &str) {
        self.report(self.evaluate(source, source_url));
    }

    pub fn take_queued_scripts(&self) -> Vec<QueuedScript> {
        mem::replace(&mut self.host.borrow_mut().scripts, Vec::new())
    }

    pub fn take_requests(&self) -> Vec<HttpRequest> {
        mem::replace(&mut self.host.borrow_mut().requests, Vec::new())
    }

    pub fn finish_request(&self, id: usize, response: &Response) {
        let headers: Vec<String> = response.headers
            .iter()
            .map(|&(ref name, ref value)| format!("[{},{}]", dom::json_string(name), dom::json_string(value)))
            .collect();
        let source = format!("__snag.requestDone({}, {}, {}, [{}], {})",
                             id,
                             response.status,
                             dom::json_string(&response.url.to_string()),
                             headers.join(","),
                             dom::json_string(&response.text()));
        self.report(self.evaluate(&source, "snag:request"));
    }

    pub fn fail_request(&self, id: usize) {
        self.report(self.evaluate(&format!("__snag.requestFailed({})", id), "snag:request"));
    }

    pub fn take_navigation(&self) -> Option<Navigation> {
        self.host.borrow_mut().navigation.take()
    }

    pub fn take_history_entry(&self) -> Option<HistoryEntry> {
        self.host.borrow_mut().history_entry.take()
    }

    pub fn take_traversal(&self) -> Option<i32> {
        self.host.borrow_mut().traversal.take()
    }

    pub fn remember_state(&self, url: &Url) {
        let source = format!("__snag.rememberState({})", dom::json_string(&url.to_string()));
        self.report(self.evaluate(&source, "snag:history"));
    }

    pub fn pop_state(&self, url: &Url) {
        self.report(self.evaluate(&format!("__snag.popState({})", dom::json_string(&url.to_string())), "snag:history"));
    }

    pub fn dispatch_window_event(&self, event_type: &str) {
        let source = format!("window.dispatchEvent(new Event({}))", dom::json_string(event_type));
        self.report(self.evaluate(&source, "snag:event"));
    }

    pub fn set_layout(&self, page: &Page, viewport_width: f32, viewport_height: f32) {
        let boxes: Vec<String> = page.content
            .node_boxes()
            .iter()
            .map(|(id, &(left, top, right, bottom))| {
                format!("{},{},{},{},{}", id, left as i32, top as i32, (right - left) as i32, (bottom - top) as i32)
            })
            .collect();
        let source = format!("__snag.setLayout({}, {}, {}, {})",
                             viewport_width as i32,
                             viewport_height as i32,
                             page.height as i32,
                             dom::json_string(&boxes.join(";")));
        self.report(self.evaluate(&source, "snag:layout"));
    }

    pub fn set_scroll(&self, scroll_y: f32) {
        self.report(self.evaluate(&format!("__snag.setScroll({})", scroll_y as i32), "snag:scroll"));
    }

    pub fn take_scroll_request(&self) -> Option<f32> {
        self.host.borrow_mut().scroll_request.take()
    }

    pub fn set_url(&self, url: &Url) {
        let source = format!("__snag.setUrl({})", dom::json_string(&url.to_string()));
        self.report(self.evaluate(&source, "snag:url"));
    }

    pub fn run_queued(&self, script: &QueuedScript, source_url: &str, text: &str) {
        self.report(self.evaluate(&format!("__snag.enterScript({})", script.id), "snag:script"));
        self.run(text, source_url);
        self.report(self.evaluate(&format!("__snag.leaveScript({}, true)", script.id), "snag:script"));
    }

    pub fn fail_queued(&self, script: &QueuedScript) {
        self.report(self.evaluate(&format!("__snag.leaveScript({}, false)", script.id), "snag:script"));
    }

    pub fn ready(&self) {
        self.report(self.evaluate("__snag.ready()", "snag:ready"));
    }

    pub fn tick(&self) {
        self.report(self.evaluate("__snag.tick()", "snag:tick"));
    }

    pub fn click(&self, node_id: usize) -> bool {
        match self.evaluate(&format!("__snag.click({})", node_id), "snag:click") {
            Ok(outcome) => outcome == "prevented",
            Err(error) => {
                self.report(Err(error));
                false
            }
        }
    }

    pub fn has_focused_field(&self) -> bool {
        self.evaluate("__snag.hasFocusedField()", "snag:focus").map(|answer| answer == "true").unwrap_or(false)
    }

    pub fn type_text(&self, text: &str) {
        self.report(self.evaluate(&format!("__snag.typeText({})", dom::json_string(text)), "snag:keys"));
    }

    pub fn press_key(&self, key: &str) {
        self.report(self.evaluate(&format!("__snag.pressKey({})", dom::json_string(key)), "snag:keys"));
    }

    pub fn take_changes(&self) -> Option<Node> {
        match self.evaluate("__snag.takeChanges()", "snag:sync") {
            Ok(ref markup) if !markup.is_empty() => Some(html::parse(markup)),
            Ok(_) => None,
            Err(error) => {
                self.report(Err(error));
                None
            }
        }
    }

    fn report(&self, outcome: Result<String, String>) {
        if let Err(error) = outcome {
            let _ = writeln!(io::stderr(), "script error: {}", error);
        }
    }

    pub fn evaluate(&self, source: &str, source_url: &str) -> Result<String, String> {
        unsafe {
            let script = JsString::new(source);
            let url = JsString::new(source_url);
            let mut exception = ptr::null();
            let result = JSEvaluateScript(self.context, script.0, ptr::null(), url.0, 1, &mut exception);
            if !exception.is_null() {
                return Err(value_to_string(self.context, exception));
            }
            Ok(value_to_string(self.context, result))
        }
    }

    fn define(&self, name: &str, callback: JSCallback) {
        unsafe {
            let name = JsString::new(name);
            let function = JSObjectMakeFunctionWithCallback(self.context, name.0, callback);
            let global = JSContextGetGlobalObject(self.context);
            JSObjectSetProperty(self.context, global, name.0, function, 0, ptr::null_mut());
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { JSGlobalContextRelease(self.context) };
    }
}

unsafe fn create_context_with_host_slot() -> JSContextRef {
    let definition = ClassDefinition {
        version: 0,
        attributes: 0,
        names_and_callbacks: [ptr::null(); 15],
    };
    let class = JSClassCreate(&definition);
    let context = JSGlobalContextCreate(class);
    JSClassRelease(class);
    context
}

unsafe fn host<'a>(context: JSContextRef) -> &'a RefCell<Host> {
    &*(JSObjectGetPrivate(JSContextGetGlobalObject(context)) as *const RefCell<Host>)
}

struct JsString(JSStringRef);

impl JsString {
    fn new(text: &str) -> JsString {
        let characters: Vec<u16> = text.encode_utf16().collect();
        JsString(unsafe { JSStringCreateWithCharacters(characters.as_ptr(), characters.len()) })
    }

    fn to_string(&self) -> String {
        unsafe {
            let length = JSStringGetLength(self.0);
            String::from_utf16_lossy(slice::from_raw_parts(JSStringGetCharactersPtr(self.0), length))
        }
    }
}

impl Drop for JsString {
    fn drop(&mut self) {
        unsafe { JSStringRelease(self.0) };
    }
}

unsafe fn value_to_string(context: JSContextRef, value: JSValueRef) -> String {
    let string = JSValueToStringCopy(context, value, ptr::null_mut());
    if string.is_null() {
        return String::new();
    }
    JsString(string).to_string()
}

unsafe fn arguments(context: JSContextRef, count: usize, values: *const JSValueRef) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }
    slice::from_raw_parts(values, count).iter().map(|&value| value_to_string(context, value)).collect()
}

extern "C" fn stop_script(_context: JSContextRef, _callback_context: *const c_void) -> bool {
    let _ = writeln!(io::stderr(), "script stopped: ran longer than {} seconds", SCRIPT_TIME_LIMIT_SECONDS);
    true
}

extern "C" fn log(context: JSContextRef,
                  _function: JSObjectRef,
                  _this: JSObjectRef,
                  count: usize,
                  values: *const JSValueRef,
                  _exception: *mut JSValueRef)
                  -> JSValueRef {
    unsafe {
        let message = arguments(context, count, values).join(" ");
        let _ = writeln!(io::stderr(), "console: {}", message);
        JSValueMakeUndefined(context)
    }
}

extern "C" fn queue_script(context: JSContextRef,
                           _function: JSObjectRef,
                           _this: JSObjectRef,
                           count: usize,
                           values: *const JSValueRef,
                           _exception: *mut JSValueRef)
                           -> JSValueRef {
    unsafe {
        let mut fields = arguments(context, count, values).into_iter();
        let id = fields.next().and_then(|id| id.parse().ok()).unwrap_or(0);
        let source = fields.next().unwrap_or(String::new());
        let text = fields.next().unwrap_or(String::new());
        host(context).borrow_mut().scripts.push(QueuedScript {
            id: id,
            source: if source.is_empty() { None } else { Some(source) },
            text: text,
        });
        JSValueMakeUndefined(context)
    }
}

extern "C" fn request(context: JSContextRef,
                      _function: JSObjectRef,
                      _this: JSObjectRef,
                      count: usize,
                      values: *const JSValueRef,
                      _exception: *mut JSValueRef)
                      -> JSValueRef {
    unsafe {
        let mut fields = arguments(context, count, values).into_iter();
        let id = fields.next().and_then(|id| id.parse().ok()).unwrap_or(0);
        let method = fields.next().unwrap_or("GET".to_string());
        let url = fields.next().unwrap_or(String::new());
        let headers = fields.next().unwrap_or(String::new());
        let body = fields.next().unwrap_or(String::new());
        host(context).borrow_mut().requests.push(HttpRequest {
            id: id,
            method: method,
            url: url,
            headers: parse_header_lines(&headers),
            body: body,
        });
        JSValueMakeUndefined(context)
    }
}

fn parse_header_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            line.find(':').map(|colon| (line[..colon].trim().to_string(), line[colon + 1..].trim().to_string()))
        })
        .collect()
}

extern "C" fn navigate(context: JSContextRef,
                       _function: JSObjectRef,
                       _this: JSObjectRef,
                       count: usize,
                       values: *const JSValueRef,
                       _exception: *mut JSValueRef)
                       -> JSValueRef {
    unsafe {
        let url = arguments(context, count, values).into_iter().next().unwrap_or(String::new());
        host(context).borrow_mut().navigation = Some(Navigation {
            url: url,
            post_body: None,
        });
        JSValueMakeUndefined(context)
    }
}

extern "C" fn submit(context: JSContextRef,
                     _function: JSObjectRef,
                     _this: JSObjectRef,
                     count: usize,
                     values: *const JSValueRef,
                     _exception: *mut JSValueRef)
                     -> JSValueRef {
    unsafe {
        let mut fields = arguments(context, count, values).into_iter();
        let url = fields.next().unwrap_or(String::new());
        host(context).borrow_mut().navigation = Some(Navigation {
            url: url,
            post_body: Some(fields.next().unwrap_or(String::new())),
        });
        JSValueMakeUndefined(context)
    }
}

extern "C" fn push_url(context: JSContextRef,
                       _function: JSObjectRef,
                       _this: JSObjectRef,
                       count: usize,
                       values: *const JSValueRef,
                       _exception: *mut JSValueRef)
                       -> JSValueRef {
    unsafe {
        let mut fields = arguments(context, count, values).into_iter();
        let url = fields.next().unwrap_or(String::new());
        host(context).borrow_mut().history_entry = Some(HistoryEntry {
            url: url,
            is_replacement: fields.next().map_or(false, |kind| kind == "replace"),
        });
        JSValueMakeUndefined(context)
    }
}

extern "C" fn traverse(context: JSContextRef,
                       _function: JSObjectRef,
                       _this: JSObjectRef,
                       count: usize,
                       values: *const JSValueRef,
                       _exception: *mut JSValueRef)
                       -> JSValueRef {
    unsafe {
        let step = arguments(context, count, values).into_iter().next().and_then(|step| step.parse().ok());
        host(context).borrow_mut().traversal = step;
        JSValueMakeUndefined(context)
    }
}

extern "C" fn scroll_to(context: JSContextRef,
                        _function: JSObjectRef,
                        _this: JSObjectRef,
                        count: usize,
                        values: *const JSValueRef,
                        _exception: *mut JSValueRef)
                        -> JSValueRef {
    unsafe {
        let target = arguments(context, count, values).into_iter().next().and_then(|y| y.parse().ok());
        host(context).borrow_mut().scroll_request = target;
        JSValueMakeUndefined(context)
    }
}

extern "C" fn parse_html(context: JSContextRef,
                         _function: JSObjectRef,
                         _this: JSObjectRef,
                         count: usize,
                         values: *const JSValueRef,
                         _exception: *mut JSValueRef)
                         -> JSValueRef {
    unsafe {
        let markup = arguments(context, count, values).into_iter().next().unwrap_or(String::new());
        let json = JsString::new(&html::parse(&markup).to_json());
        JSValueMakeString(context, json.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Runtime;
    use html;
    use url::Url;

    #[test]
    fn evaluates_expressions() {
        assert_eq!(Runtime::new().evaluate("6 * 7", "test").unwrap(), "42");
    }

    #[test]
    fn scripts_change_the_document() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p id=greeting>hi</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.take_changes();
        runtime.run("document.getElementById('greeting').textContent = 'hello'", "test");
        assert_eq!(runtime.take_changes().unwrap().text_content(), "hello");
    }

    #[test]
    fn clicks_run_inline_handlers() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<button id=go onclick=\"this.textContent='done'\">go</button>"),
                     &Url::parse("http://example.com/").unwrap());
        let node_id = runtime.evaluate("document.getElementById('go')._id", "test").unwrap();
        runtime.click(node_id.parse().unwrap());
        assert_eq!(runtime.take_changes().unwrap().text_content(), "done");
    }

    #[test]
    fn clicks_bubble_to_ancestors() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<div id=menu><span id=item>open</span></div>"),
                     &Url::parse("http://example.com/").unwrap());
        runtime.run("document.getElementById('menu').addEventListener('click', function (event) {
                       event.currentTarget.textContent = 'opened';
                     })",
                    "test");
        let node_id = runtime.evaluate("document.getElementById('item')._id", "test").unwrap();
        runtime.click(node_id.parse().unwrap());
        assert_eq!(runtime.take_changes().unwrap().text_content(), "opened");
    }

    #[test]
    fn runs_due_timers_on_tick() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p id=clock>waiting</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("setTimeout(function () { document.getElementById('clock').textContent = 'ticked'; }, 0)",
                    "test");
        runtime.tick();
        assert_eq!(runtime.take_changes().unwrap().text_content(), "ticked");
    }

    #[test]
    fn parses_inner_html() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<ul id=list></ul>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("document.getElementById('list').innerHTML = '<li>a</li><li>b &amp; c</li>'", "test");
        assert_eq!(runtime.evaluate("document.querySelectorAll('li')[1].textContent", "test").unwrap(),
                   "b & c");
    }

    #[test]
    fn queues_scripts_added_after_load() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<body><script>var early = 1;</script></body>"),
                     &Url::parse("http://example.com/").unwrap());
        runtime.take_queued_scripts();
        runtime.run("var script = document.createElement('script');
                     script.src = 'late.js';
                     document.body.appendChild(script);",
                    "test");
        assert_eq!(runtime.take_queued_scripts()[0].source, Some("late.js".to_string()));
    }

    #[test]
    fn location_assignments_request_navigation() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p>here</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("location.href = '/next'", "test");
        assert_eq!(runtime.take_navigation().map(|navigation| navigation.url), Some("/next".to_string()));
    }

    #[test]
    fn fetch_promises_settle_when_requests_finish() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p id=out>waiting</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("fetch('/data').then(function (response) { return response.text(); })
                       .then(function (text) { document.getElementById('out').textContent = text; })",
                    "test");
        let request = runtime.take_requests().remove(0);
        runtime.run(&format!("__snag.requestDone({}, 200, '/data', [], 'arrived')", request.id), "test");
        assert_eq!(runtime.take_changes().unwrap().text_content(), "arrived");
    }

    #[test]
    fn typing_edits_the_focused_field() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<input id=query value=snag>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("document.getElementById('query').focus()", "test");
        runtime.type_text("s!");
        runtime.press_key("Backspace");
        assert_eq!(runtime.evaluate("document.getElementById('query').value", "test").unwrap(), "snags");
    }

    #[test]
    fn enter_submits_the_form_as_a_query() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<form action=/search><input name=q value='rust 1.9'></form>"),
                     &Url::parse("http://example.com/").unwrap());
        runtime.run("document.querySelector('input').focus()", "test");
        runtime.press_key("Enter");
        assert_eq!(runtime.take_navigation().map(|navigation| navigation.url),
                   Some("/search?q=rust+1.9".to_string()));
    }

    #[test]
    fn clicking_a_label_toggles_its_checkbox() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<label id=label><input type=checkbox id=box> News</label>"),
                     &Url::parse("http://example.com/").unwrap());
        let node_id = runtime.evaluate("document.getElementById('label')._id", "test").unwrap();
        runtime.click(node_id.parse().unwrap());
        assert_eq!(runtime.evaluate("document.getElementById('box').checked", "test").unwrap(), "true");
    }

    #[test]
    fn unchecked_boxes_stay_out_of_submissions() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<form action=/s><input name=q value=a><input type=checkbox name=all></form>"),
                     &Url::parse("http://example.com/").unwrap());
        runtime.run("document.querySelector('form').submit()", "test");
        assert_eq!(runtime.take_navigation().map(|navigation| navigation.url), Some("/s?q=a".to_string()));
    }

    #[test]
    fn missing_pages_are_not_ok() {
        let runtime = Runtime::new();
        assert_eq!(runtime.evaluate("new Response('', { status: 404 }).ok", "test").unwrap(), "false");
    }

    #[test]
    fn bounding_boxes_follow_layout_and_scroll() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p id=para>text</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("var id = document.getElementById('para')._id;
                     __snag.setLayout(800, 600, 2000, id + ',10,500,300,20');
                     __snag.setScroll(120);",
                    "test");
        assert_eq!(runtime.evaluate("document.getElementById('para').getBoundingClientRect().top", "test").unwrap(),
                   "380");
    }

    #[test]
    fn blank_documents_parse_markup_apart_from_the_page() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<html><body><p>page</p></body></html>"), &Url::parse("http://example.com/").unwrap());
        let source = "var blank = document.implementation.createHTMLDocument('');
                      blank.body.innerHTML = '<b>parsed</b>';
                      blank.body.firstChild instanceof Element && document.body.textContent === 'page'";
        assert_eq!(runtime.evaluate(source, "test").unwrap(), "true");
    }

    #[test]
    fn resolves_relative_urls() {
        let runtime = Runtime::new();
        let source = "new URL('../b?q=1', 'http://example.com/docs/a/page').searchParams.get('q')";
        assert_eq!(runtime.evaluate(source, "test").unwrap(), "1");
    }

    #[test]
    fn round_trips_base64() {
        let runtime = Runtime::new();
        assert_eq!(runtime.evaluate("atob(btoa('snag 2017'))", "test").unwrap(), "snag 2017");
    }

    #[test]
    fn matches_pseudo_classes_and_attribute_operators() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<ul><li>a</li><li class=x data-kind=nav-top>b</li><li>c</li></ul>"),
                     &Url::parse("http://example.com/").unwrap());
        let source = "[document.querySelector('li:nth-child(2)[data-kind^=nav]').className,
                       document.querySelectorAll('li:not(.x)').length,
                       document.querySelector('li:last-child').textContent].join()";
        assert_eq!(runtime.evaluate(source, "test").unwrap(), "x,2,c");
    }

    #[test]
    fn matches_general_sibling_combinators() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<div><h2>t</h2><p>a</p><p class=late>b</p></div>"),
                     &Url::parse("http://example.com/").unwrap());
        assert_eq!(runtime.evaluate("document.querySelectorAll('h2 ~ p').length", "test").unwrap(), "2");
    }

    #[test]
    fn dataset_reads_and_writes_data_attributes() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<div id=card data-user-id=7></div>"), &Url::parse("http://example.com/").unwrap());
        runtime.run("var card = document.getElementById('card'); card.dataset.isOpen = 'yes'", "test");
        assert_eq!(runtime.evaluate("card.dataset.userId + card.getAttribute('data-is-open')", "test").unwrap(),
                   "7yes");
    }

    #[test]
    fn reading_styles_leaves_the_page_clean() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<p id=para style='color: red'>x</p>"), &Url::parse("http://example.com/").unwrap());
        runtime.take_changes();
        runtime.run("document.getElementById('para').style.color", "test");
        assert!(runtime.take_changes().is_none());
    }

    #[test]
    fn adjacent_siblings_skip_whitespace() {
        let runtime = Runtime::new();
        runtime.load(&html::parse("<div><h2>t</h2>\n<p>a</p></div>"), &Url::parse("http://example.com/").unwrap());
        assert_eq!(runtime.evaluate("document.querySelectorAll('h2 + p').length", "test").unwrap(), "1");
    }

    #[test]
    fn urls_without_a_query_have_no_question_mark() {
        let runtime = Runtime::new();
        assert_eq!(runtime.evaluate("new URL('http://example.com/a').href", "test").unwrap(), "http://example.com/a");
    }

    #[test]
    fn pop_state_restores_the_pushed_state() {
        let runtime = Runtime::new();
        let url = Url::parse("http://example.com/").unwrap();
        runtime.load(&html::parse("<p>x</p>"), &url);
        runtime.run("history.pushState({ page: 2 }, '', '/two');
                     window.addEventListener('popstate', function (event) { window.popped = event.state.page; });",
                    "test");
        let pushed = Url::parse("http://example.com/two").unwrap();
        runtime.remember_state(&pushed);
        runtime.run("history.state = null", "test");
        runtime.pop_state(&pushed);
        assert_eq!(runtime.evaluate("window.popped + location.pathname", "test").unwrap(), "2/two");
    }

    #[test]
    fn reports_exceptions() {
        assert!(Runtime::new().evaluate("missing()", "test").is_err());
    }
}
