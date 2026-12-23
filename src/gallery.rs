use iced::Size;

use crate::app::AppState;
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::AppEnvironment;
use crate::domain::group::Group;
use crate::domain::request::HttpMethod;
use crate::domain::response::HttpResponse;
use crate::message::{
    AppMsg, CaptureMsg, CookiesMsg, EnvMsg, FindMsg, GraphqlMsg, LoadMsg, MenuId, Message,
    PaletteMsg, RequestMsg, RequestTab, ResponseMsg, ResponseTab, RunnerMsg, SettingsMsg,
    SidebarMsg, SidebarPanel,
};
use crate::state::response_view::Sent;
use crate::state::sidebar::AuthTarget;
use crate::test_support::{TempDir, complete};
use crate::test_window::TestWindow;
use crate::ui::settings::Page;
use crate::ui::theme::{LOOM_DARK, LOOM_LIGHT};
use loom_core::domain::history::HistorySummary;

const WIDE: Size = Size::new(1280.0, 800.0);
const NARROW: Size = Size::new(960.0, 700.0);
const BODY: &str = r#"{
  "data": [
    { "id": 41, "name": "Linen warp yarn", "price": 18.5, "in_stock": true },
    { "id": 42, "name": "Indigo weft cone", "price": 24, "in_stock": false }
  ],
  "next": null,
  "total": 2
}"#;

struct Gallery {
    state: AppState,
    prefix: String,
    size: Size,
    _dir: TempDir,
}

impl Gallery {
    fn empty(theme: usize, size: Size) -> Self {
        let dir = TempDir::new("gallery");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.horizontal_layout = size.width >= WIDE.width;
        state.chrome.window = Some(size);
        let shade = if theme == LOOM_DARK { "dark" } else { "light" };
        let mut gallery = Gallery {
            state,
            prefix: format!("{shade}_{}", size.width),
            size,
            _dir: dir,
        };
        gallery.send(Message::Settings(SettingsMsg::ThemeChanged(theme)));
        gallery
    }

    fn stocked(theme: usize, size: Size) -> Self {
        let mut gallery = Self::empty(theme, size);
        stock(&mut gallery.state);
        gallery.send(Message::Sidebar(SidebarMsg::RequestOpened("list".into())));
        gallery.answer(200, "OK", BODY);
        gallery
    }

    fn send(&mut self, message: Message) {
        let task = crate::app::update::update(&mut self.state, message);
        complete(&mut self.state, task);
    }

    fn answer(&mut self, status: u16, status_text: &str, body: &str) {
        let headers = [
            ("content-type", "application/json; charset=utf-8"),
            ("cache-control", "no-store"),
            ("x-request-id", "7f3c9a"),
        ];
        let tab = self.state.tabs.active_tab_mut();
        tab.set_viewer_content(body, true);
        tab.set_response(
            HttpResponse {
                status,
                status_text: status_text.into(),
                headers: headers.map(|(k, v)| (k.into(), v.into())).into(),
                body: body.into(),
                body_size: body.len(),
                duration_ms: 142,
                ..HttpResponse::default()
            },
            30_000,
        );
    }

    fn shoot(&self, name: &str) {
        TestWindow::sized(self.size).save(&self.state, &format!("{}_{name}", self.prefix));
    }

    fn shoot_after(&mut self, name: &str, message: Message) {
        self.send(message);
        self.shoot(name);
    }
}

fn stock(state: &mut AppState) {
    state.environments = vec![
        AppEnvironment {
            id: "staging".into(),
            name: "Staging".into(),
            variables: [
                ("base_url".to_owned(), "https://api.example.com".to_owned()),
                ("token".to_owned(), "hidden".to_owned()),
            ]
            .into(),
            secret: ["token".to_owned()].into(),
            is_active: true,
            ..Default::default()
        },
        AppEnvironment {
            id: "production".into(),
            name: "Production".into(),
            protected: true,
            ..Default::default()
        },
    ];
    let shop = Collection::new("Yarn shop".into());
    let folder = Group::new(shop.id.clone(), true, "Orders".into(), 0);
    let requests = [
        (
            "list",
            "List products",
            HttpMethod::Get,
            "/products?page=1",
            None,
        ),
        ("add", "Add a product", HttpMethod::Post, "/products", None),
        (
            "price",
            "Change the price",
            HttpMethod::Patch,
            "/products/42",
            None,
        ),
        (
            "open",
            "Open an order",
            HttpMethod::Put,
            "/orders/7",
            Some(folder.id.clone()),
        ),
        (
            "cancel",
            "Cancel an order",
            HttpMethod::Delete,
            "/orders/7",
            Some(folder.id.clone()),
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(order, (id, name, method, path, group_id))| {
        let mut request = SavedRequest::new_in(shop.id.clone(), name.into());
        request.id = id.into();
        request.method = method;
        request.url = format!("{{{{base_url}}}}{path}");
        request.group_id = group_id;
        request.sort_order = i64::try_from(order).unwrap_or(0);
        request
    })
    .collect();
    state.sidebar.expanded.insert(shop.id.clone());
    state.sidebar.expanded.insert(folder.id.clone());
    state.requests.insert(shop.id.clone(), requests);
    state.groups.push(folder);
    state.collections.push(shop);
    let now = chrono::Utc::now().timestamp_millis();
    state.history = [
        ("GET", "https://api.example.com/products?page=1", 200),
        ("POST", "https://api.example.com/products", 422),
        ("DELETE", "https://api.example.com/orders/7", 500),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (method, url, status))| HistorySummary {
        id: format!("sent-{index}"),
        timestamp: now,
        method: method.into(),
        url: url.into(),
        status,
        duration_ms: 142,
    })
    .collect();
}

fn shoot_empty(theme: usize, size: Size) {
    let mut gallery = Gallery::empty(theme, size);
    gallery.shoot("start");
    let panel = |panel| Message::Sidebar(SidebarMsg::PanelSelected(panel));
    gallery.shoot_after("empty_history", panel(SidebarPanel::History));
    gallery.shoot_after("empty_environments", panel(SidebarPanel::Environments));
    gallery.shoot_after("empty_mocks", panel(SidebarPanel::Mocks));
    gallery.shoot_after("empty_git", panel(SidebarPanel::Git));
    gallery.shoot_after("no_response", Message::Request(RequestMsg::NewTab));
}

fn shoot_workspace(theme: usize, size: Size) {
    let mut gallery = Gallery::stocked(theme, size);
    gallery.shoot("response");
    for (name, tab) in [
        ("headers", RequestTab::Headers),
        ("body", RequestTab::Body),
        ("auth", RequestTab::Auth),
        ("scripts", RequestTab::Scripts),
        ("checks", RequestTab::Checks),
        ("examples", RequestTab::Examples),
        ("request_settings", RequestTab::Settings),
    ] {
        gallery.shoot_after(name, Message::Request(RequestMsg::TabSelected(tab)));
    }
    for (name, tab) in [
        ("response_headers", ResponseTab::Headers),
        ("response_cookies", ResponseTab::Cookies),
        ("response_tests", ResponseTab::Tests),
        ("response_request", ResponseTab::Request),
    ] {
        gallery.shoot_after(name, Message::Response(ResponseMsg::TabSelected(tab)));
    }
    gallery.shoot_after(
        "menu_new",
        Message::App(AppMsg::MenuToggled(MenuId::SidebarNew)),
    );
    gallery.shoot_after(
        "menu_method",
        Message::App(AppMsg::MenuToggled(MenuId::Method)),
    );
    gallery.send(Message::App(AppMsg::MenuDismissed));
    gallery.shoot_after("collapsed", Message::Sidebar(SidebarMsg::ToggleCollapsed));
    gallery.send(Message::Sidebar(SidebarMsg::ToggleCollapsed));
    let tab = gallery.state.tabs.active_tab_mut();
    tab.is_loading = true;
    tab.sent = Some(Sent::new(
        &HttpMethod::Get,
        "https://api.example.com/products?page=1",
        std::time::Instant::now() - std::time::Duration::from_millis(1100),
    ));
    gallery.shoot("sending");
    let tab = gallery.state.tabs.active_tab_mut();
    tab.is_loading = false;
    tab.active_response_tab = ResponseTab::Body;
    if let Some(response) = &mut tab.response {
        response.body_stored = true;
    }
    gallery.shoot("cut_response");
    gallery.state.tabs.active_tab_mut().is_loading = true;
    let mut download = crate::state::download::Download::to("users.json".into());
    download.progress = loom_http::Progress {
        written: 35_861_299,
        expected: Some(104_857_600),
    };
    gallery.state.tabs.active_tab_mut().download = Some(download);
    gallery.shoot("saving");
    gallery.state.tabs.active_tab_mut().download = None;
}

const YARN_SCHEMA: &str = r#"
"Everything the shop offers"
type Query {
  "One product by its number"
  product(id: ID!): Product
  "Products in the order of the shelf"
  products(first: Int = 20, colour: Colour): [Product!]!
  orders(state: OrderState): [Order!]!
}
type Mutation { addProduct(name: String!, price: Float!): Product! }
type Product {
  id: ID!
  "Shown on the label"
  name: String!
  price: Float!
  colour: Colour
  weight: Int @deprecated(reason: "Use grams")
  grams: Int
}
type Order { id: ID! products: [Product!]! state: OrderState! }
enum Colour { INDIGO LINEN MADDER }
enum OrderState { OPEN SENT }
"#;

fn shoot_graphql(theme: usize, size: Size) {
    let mut gallery = Gallery::stocked(theme, size);
    gallery.send(Message::Sidebar(SidebarMsg::RequestOpened("add".into())));
    let tab = gallery.state.tabs.active_tab_mut();
    tab.body_type = crate::domain::request::BodyType::GraphQL;
    tab.active_request_tab = RequestTab::Body;
    let write = |gallery: &mut Gallery, query: &str| {
        for msg in [
            iced_code_editor::Message::SelectAll,
            iced_code_editor::Message::Paste(query.to_owned()),
        ] {
            gallery.send(Message::Request(RequestMsg::BodyEdited(msg)));
        }
    };
    write(
        &mut gallery,
        "query {\n  products(first: 5) {\n    id\n  }\n}",
    );
    gallery.shoot("graphql_no_schema");
    let path = gallery._dir.path().join("shop.graphql");
    std::fs::write(&path, YARN_SCHEMA).expect("the schema is written");
    let tab_id = gallery.state.tabs.active_tab().id.clone();
    gallery.send(Message::Graphql(GraphqlMsg::FilePicked { tab_id, path }));
    gallery.shoot_after(
        "graphql_explorer",
        Message::Graphql(GraphqlMsg::ExplorerToggled),
    );
    gallery.shoot_after(
        "graphql_type",
        Message::Graphql(GraphqlMsg::TypeOpened("Product".into())),
    );
    gallery.send(Message::Graphql(GraphqlMsg::ExplorerToggled));
    write(
        &mut gallery,
        "query {\n  products(first: 5) {\n    colr\n    pri\n  }\n}",
    );
    gallery.shoot("graphql_problems");
    gallery.send(Message::Request(RequestMsg::BodyEdited(
        iced_code_editor::Message::GotoPosition(3, 7),
    )));
    gallery.shoot_after(
        "graphql_suggestions",
        Message::Graphql(GraphqlMsg::SuggestionsAsked),
    );
}

fn shoot_failure(theme: usize, size: Size) {
    let mut gallery = Gallery::stocked(theme, size);
    gallery.state.tabs.active_tab_mut().set_response(
        HttpResponse {
            error: Some("Connection failed: Connection refused (os error 111)".to_owned()),
            ..HttpResponse::default()
        },
        30_000,
    );
    gallery.shoot("failed");
}

fn shoot_panels(theme: usize, size: Size) {
    let mut gallery = Gallery::stocked(theme, size);
    let panel = |panel| Message::Sidebar(SidebarMsg::PanelSelected(panel));
    gallery.shoot_after("history", panel(SidebarPanel::History));
    gallery.shoot_after("environments", panel(SidebarPanel::Environments));
    gallery.shoot_after("mocks", panel(SidebarPanel::Mocks));
    gallery.shoot_after("git", panel(SidebarPanel::Git));
    gallery.send(panel(SidebarPanel::Collections));
    gallery.shoot_after("capture", Message::Capture(CaptureMsg::Toggled));
}

fn shoot_dialogs(theme: usize, size: Size) {
    let collection = |gallery: &Gallery| gallery.state.collections[0].id.clone();
    let mut gallery = Gallery::stocked(theme, size);
    for page in Page::ALL {
        gallery.shoot_after(
            &format!("settings_{page:?}").to_lowercase(),
            Message::Settings(SettingsMsg::PageSelected(page)),
        );
    }
    gallery.send(Message::Settings(SettingsMsg::Closed));
    gallery.shoot_after("palette", Message::Palette(PaletteMsg::Open));
    gallery.send(Message::Palette(PaletteMsg::Close));
    gallery.shoot_after("import", Message::Request(RequestMsg::OpenImportDialog));
    gallery.send(Message::Request(RequestMsg::CloseImportDialog));
    gallery.shoot_after("save_as", Message::Request(RequestMsg::SaveRequestAs));
    gallery.state.save_dialog = None;
    gallery.shoot_after("cookies", Message::Cookies(CookiesMsg::Opened));
    gallery.send(Message::Cookies(CookiesMsg::Closed));
    gallery.shoot_after("find", Message::Find(FindMsg::Opened));
    gallery.send(Message::Find(FindMsg::Closed));
    gallery.shoot_after("matrix", Message::Env(EnvMsg::MatrixOpened));
    gallery.send(Message::Env(EnvMsg::MatrixClosed));
    let target = AuthTarget::Collection(collection(&gallery));
    gallery.shoot_after("load", Message::Load(LoadMsg::Opened(target.clone())));
    gallery.send(Message::Load(LoadMsg::Closed));
    gallery.shoot_after("runner", Message::Runner(RunnerMsg::Opened(target)));
}

fn shoot_all(theme: usize, size: Size) {
    if std::env::var_os("LOOM_BENCH_SHOTS").is_none() {
        return;
    }
    shoot_empty(theme, size);
    shoot_workspace(theme, size);
    shoot_failure(theme, size);
    shoot_graphql(theme, size);
    shoot_panels(theme, size);
    shoot_dialogs(theme, size);
}

#[test]
#[ignore = "writes screenshots to LOOM_BENCH_SHOTS"]
fn light_screens_in_a_wide_window() {
    shoot_all(LOOM_LIGHT, WIDE);
}

#[test]
#[ignore = "writes screenshots to LOOM_BENCH_SHOTS"]
fn dark_screens_in_a_wide_window() {
    shoot_all(LOOM_DARK, WIDE);
}

#[test]
#[ignore = "writes screenshots to LOOM_BENCH_SHOTS"]
fn light_screens_in_a_narrow_window() {
    shoot_all(LOOM_LIGHT, NARROW);
}

#[test]
#[ignore = "writes screenshots to LOOM_BENCH_SHOTS"]
fn dark_screens_in_a_narrow_window() {
    shoot_all(LOOM_DARK, NARROW);
}
