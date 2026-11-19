//! mm-structure slice: examples of each structure type (C4, architecture,
//! block and packet diagrams), each with the labels a reader should find
//! drawn. Original content, written for Note Lab.

/// (name, source, labels that must be drawn).
pub(crate) const STRUCTURE: [(&str, &str, &[&str]); 17] = [
    (
        "c4-context",
        C4_CONTEXT,
        &[
            "Field surveyor",
            "Survey Hub",
            "[Software System]",
            "Map tiles",
            "[Enterprise]",
        ],
    ),
    (
        "c4-container",
        C4_CONTAINER,
        &[
            "Tracking API",
            "[Container: Rust, axum]",
            "Scan events",
            "Parcel store",
            "[JSON/HTTPS]",
        ],
    ),
    (
        "c4-component",
        C4_COMPONENT,
        &[
            "Booking service",
            "[Component: Rust]",
            "Rate cache",
            "Label printer",
        ],
    ),
    (
        "c4-tags",
        C4_TAGS,
        &[
            "Legend",
            "legacy system",
            "asynchronous",
            "Edge proxy",
            "[Envoy]",
        ],
    ),
    (
        "c4-settings",
        C4_SETTINGS,
        &["Rider", "Dispatch", "Driver app", "Mobile app: Kotlin]"],
    ),
    (
        "c4-dynamic",
        C4_DYNAMIC,
        &[
            "1. Fills in the booking form",
            "4. Saves the parcel",
            "Sender",
        ],
    ),
    (
        "c4-deployment",
        C4_DEPLOYMENT,
        &[
            "Cloud region",
            "[eu-west]",
            "Kubernetes cluster",
            "Backup vault",
            "Tracking app",
        ],
    ),
    (
        "architecture",
        ARCHITECTURE,
        &["Edge", "Gateway", "Orders DB", "logos:aws-lambda", "calls"],
    ),
    (
        "architecture-groups",
        ARCHITECTURE_GROUPS,
        &[
            "Ingest",
            "Storage",
            "Thumbnailer",
            "logos:aws-sqs",
            "Metadata",
        ],
    ),
    (
        "architecture-styled",
        ARCHITECTURE_STYLED,
        &["Gateway", "API", "Ledger", "Reports"],
    ),
    (
        "block",
        BLOCK,
        &["Sensors", "readings", "Time series", "Alerts"],
    ),
    (
        "block-shapes",
        BLOCK_SHAPES,
        &["Stadium", "Cylinder", "Double", "Trapezoid top", "Cross"],
    ),
    (
        "block-nested",
        BLOCK_NESTED,
        &["Front door", "Orders", "Stock", "Ledger", "writes"],
    ),
    (
        "block-routes",
        BLOCK_ROUTES,
        &["Intake", "Archive", "audit", "Review"],
    ),
    (
        "packet",
        PACKET,
        &[
            "Version",
            "Sequence",
            "Checksum",
            "Payload (variable)",
            "12 rows",
        ],
    ),
    (
        "packet-register",
        PACKET_REGISTER,
        &["Mode", "Interrupt mask", "Counter"],
    ),
    (
        "packet-styled",
        PACKET_STYLED,
        &["Opcode", "Operand", "Flags"],
    ),
];

pub(crate) const C4_CONTEXT: &str = "C4Context
    title Survey Hub: system context
    Person(surveyor, \"Field surveyor\", \"Records points and photos on site.\")
    Person_Ext(client, \"Client\", \"Reviews the finished plans.\")
    Enterprise_Boundary(firm, \"Survey firm\") {
        System(hub, \"Survey Hub\", \"Stores jobs, points and plans.\")
        SystemDb(archive, \"Plan archive\", \"Every issued plan, by job.\")
    }
    System_Ext(tiles, \"Map tiles\", \"Base maps from a tile service.\")
    Rel(surveyor, hub, \"Uploads points\", \"HTTPS\")
    Rel(hub, archive, \"Files plans in\")
    Rel(hub, tiles, \"Reads base maps\", \"XYZ tiles\")
    BiRel(client, hub, \"Reviews and approves\")
";

pub(crate) const C4_CONTAINER: &str = "C4Container
    title Parcel tracking: containers
    Person(sender, \"Sender\", \"Books and tracks parcels.\")
    System_Ext(carrier, \"Carrier network\", \"Moves the parcels.\")
    System_Boundary(track, \"Parcel tracking\") {
        Container(web, \"Web shop\", \"TypeScript, React\", \"Booking pages in the browser.\")
        Container(api, \"Tracking API\", \"Rust, axum\", \"Bookings, labels and status.\")
        ContainerQueue(events, \"Scan events\", \"NATS\", \"Scans as they happen.\")
        ContainerDb(store, \"Parcel store\", \"PostgreSQL\", \"Parcels and their history.\")
    }
    Rel(sender, web, \"Books a parcel\", \"HTTPS\")
    Rel(web, api, \"Calls\", \"JSON/HTTPS\")
    Rel(api, store, \"Reads and writes\", $techn=\"SQL\")
    Rel_Back(api, events, \"Consumes\")
    Rel_U(events, carrier, \"Is fed by\", \"NATS\")
    UpdateRelStyle(web, api, $textColor=\"#3d86c6\", $offsetX=\"6\")
    UpdateElementStyle(carrier, $bgColor=\"#7a5a1c\", $fontColor=\"white\", $borderColor=\"#5c4210\")
";

pub(crate) const C4_COMPONENT: &str = "C4Component
    title Tracking API: components
    Container(web, \"Web shop\", \"React\", \"Booking pages.\")
    Container_Boundary(api, \"Tracking API\") {
        Component(routes, \"HTTP routes\", \"axum\", \"Maps requests to handlers.\")
        Component(booking, \"Booking service\", \"Rust\", \"Validates and prices bookings.\")
        Component(status, \"Status service\", \"Rust\", \"Folds scans into a status.\")
        ComponentDb(cache, \"Rate cache\", \"Redis\", \"Prices by zone.\")
    }
    ContainerDb(store, \"Parcel store\", \"PostgreSQL\")
    Component_Ext(labels, \"Label printer\", \"ZPL\", \"Prints shipping labels.\")
    Rel(web, routes, \"Calls\", \"JSON/HTTPS\")
    Rel(routes, booking, \"Books with\")
    Rel(routes, status, \"Asks\")
    Rel_L(booking, cache, \"Looks up rates\")
    Rel(booking, store, \"Saves\", \"SQL\")
    Rel(booking, labels, \"Prints with\")
    Rel(status, store, \"Reads\", \"SQL\")
    Rel_R(status, labels, \"Sends labels to\")
    UpdateLayoutConfig($c4ShapeInRow=\"3\", $c4BoundaryInRow=\"1\")
";

pub(crate) const C4_DYNAMIC: &str = "C4Dynamic
    title Booking a parcel
    Person(sender, \"Sender\")
    Container(web, \"Web shop\", \"React\")
    Container_Boundary(api, \"Tracking API\") {
        Component(routes, \"HTTP routes\", \"axum\")
        Component(booking, \"Booking service\", \"Rust\")
    }
    ContainerDb(store, \"Parcel store\", \"PostgreSQL\")
    Rel(sender, web, \"Fills in the booking form\")
    Rel(web, routes, \"Posts the booking\", \"JSON/HTTPS\")
    Rel(routes, booking, \"Hands it over\")
    RelIndex(9, booking, store, \"Saves the parcel\", \"SQL\")
    Rel_Back(web, routes, \"Returns the label\")
";

pub(crate) const C4_DEPLOYMENT: &str = "C4Deployment
    title Parcel tracking: production
    Deployment_Node(phone, \"Customer's phone\", \"iOS or Android\") {
        Container(app, \"Tracking app\", \"Kotlin, Swift\", \"Shows where a parcel is.\")
    }
    Deployment_Node(cloud, \"Cloud region\", \"eu-west\") {
        Deployment_Node(cluster, \"Kubernetes cluster\", \"3 nodes\") {
            Node_L(pod, \"api pod\", \"x3\") {
                Container(api, \"Tracking API\", \"Rust\")
            }
        }
        Node_R(db, \"Database server\", \"PostgreSQL 16\") {
            ContainerDb(store, \"Parcel store\", \"PostgreSQL\")
        }
        Node(backup, \"Backup vault\", \"Object storage\")
    }
    Rel(app, api, \"Fetches status\", \"HTTPS\")
    Rel(api, store, \"Reads and writes\", \"SQL/TLS\")
    Rel(store, backup, \"Nightly snapshot\")
";

pub(crate) const ARCHITECTURE: &str = "architecture-beta
    group edge(cloud)[Edge]
    group core(server)[Core] in edge
    service web(internet)[Browser]
    service gw(server)[Gateway] in edge
    service fn(logos:aws-lambda)[Resizer] in core
    service db(database)[Orders DB] in core
    service files(disk)[Files] in core
    junction hub in core
    web:R --> L:gw
    gw:R -[calls]-> L:hub
    hub:R --> L:fn
    hub:B --> T:db
    db:R -- L:files
";

pub(crate) const ARCHITECTURE_GROUPS: &str = "architecture-beta
    title Photo pipeline
    group ingest(cloud)[Ingest]
    group storage(database)[Storage]
    service upload(internet)[Upload page] in ingest
    service queue(logos:aws-sqs)[Work queue] in ingest
    service worker(server)[Thumbnailer]
    junction fork
    service originals(disk)[Originals] in storage
    service meta(database)[Metadata] in storage
    upload:R --> L:queue
    queue{group}:R --> L:worker
    worker:R -- L:fork
    fork:T --> L:originals
    fork:B --> L:meta
    originals:B <--> T:meta
    align column originals meta
";

pub(crate) const BLOCK: &str = "block-beta
    columns 3
    sensors[\"Sensors\"] arrow1<[\"readings\"]>(right) gateway([\"Gateway\"])
    space:2 arrow2<[\" \"]>(down)
    store[(\"Time series\")] arrow3<[\"writes\"]>(left) ingest[\"Ingest service\"]
    block:dash:3
        columns 3
        charts[\"Charts\"] alerts{{\"Alerts\"}} reports[/\"Reports\"/]
    end
    store --> charts
    ingest --> reports
    style alerts fill:#f6d6a8,stroke:#a8741c,color:#4a3008
";

pub(crate) const BLOCK_SHAPES: &str = "block
    columns 4
    a[\"Square\"] b(\"Round\") c([\"Stadium\"]) d[[\"Subroutine\"]]
    e[(\"Cylinder\")] f((\"Circle\")) g(((\"Double\"))) h>\"Asymmetric\"]
    i{\"Rhombus\"} j{{\"Hexagon\"}} k[/\"Lean right\"/] l[\\\"Lean left\"\\]
    m[/\"Trapezoid\"\\] n[\\\"Trapezoid top\"/] o<[\"Both ways\"]>(x) p<[\"Up\"]>(up)
    q<[\"Right\"]>(right) r<[\"Left\"]>(left) s<[\"Down\"]>(down) t<[\"Cross\"]>(x, down)
";

pub(crate) const BLOCK_NESTED: &str = "block-beta
    columns 4
    door[\"Front door\"]:4
    space:4
    block:services:3
        columns 2
        orders[\"Orders\"] stock[\"Stock\"]
        block:books:2
            ledger[(\"Ledger\")] audit[[\"Audit log\"]]
        end
    end
    cache((\"Cache\"))
    door --> services
    orders -- \"writes\" --> ledger
    stock -.-> cache
    ledger --- audit
    classDef warm fill:#fde2cf,stroke:#c2652a
    class cache warm
    style books stroke-dasharray: 5 5
";

pub(crate) const PACKET: &str = "packet-beta
    title Telemetry record
    0-3: \"Version\"
    4-7: \"Kind\"
    8-15: \"Hop limit\"
    16-31: \"Sequence\"
    32-63: \"Timestamp (seconds)\"
    64-79: \"Sensor id\"
    +1: \"A\"
    +1: \"E\"
    +1: \"R\"
    +13: \"Reserved\"
    96-127: \"Checksum\"
    128-511: \"Payload (variable)\"
";

pub(crate) const PACKET_REGISTER: &str = "---
title: Status register
config:
  packet:
    bitsPerRow: 16
    bitOrder: descending
---
packet
    0: \"C\"
    1: \"Z\"
    2: \"N\"
    3: \"V\"
    4-7: \"Mode\"
    8-15: \"Interrupt mask\"
    +16: \"Counter\"
";

pub(crate) const C4_TAGS: &str = "C4Container
    title Fleet console: tags, shapes and a legend
    AddElementTag(\"legacy\", $bgColor=\"#8c5a2b\", $fontColor=\"#ffffff\", $borderColor=\"#6b4320\", $legendText=\"legacy system\")
    AddElementTag(\"service\", $shape=RoundedBoxShape(), $legendText=\"service\")
    AddElementTag(\"edge\", $shape=EightSidedShape(), $shadowing=\"true\", $legendText=\"edge proxy\")
    AddRelTag(\"async\", $lineStyle=DashedLine(), $textColor=\"#c26a12\", $lineColor=\"#c26a12\", $legendText=\"asynchronous\")
    AddBoundaryTag(\"account\", $borderColor=\"#3b78c4\", $legendText=\"cloud account\")
    Person(ops, \"Operator\", \"Watches the fleet.\")
    System_Boundary(acct, \"Fleet account\", $tags=\"account\") {
        Container(proxy, \"Edge proxy\", \"Envoy\", \"Terminates TLS.\", $tags=\"edge\")
        AddProperty(\"Owner\", \"Fleet team\")
        Container(api, \"Fleet API\", \"Go\", \"Commands and telemetry.\", $tags=\"service\", $sprite=\"go\")
        ContainerQueue(bus, \"Telemetry bus\", \"Kafka\")
    }
    System_Ext(old, \"Billing\", \"The old billing system.\", $tags=\"legacy\", $link=\"https://billing.example\")
    Rel(ops, proxy, \"Uses\", \"HTTPS\")
    Rel(proxy, api, \"Forwards to\", \"gRPC\")
    Rel_R(api, bus, \"Publishes\", $tags=\"async\")
    Rel(api, old, \"Bills through\", \"SOAP\")
    SHOW_LEGEND()
";

pub(crate) const BLOCK_ROUTES: &str = "block-beta
    columns 4
    intake[\"Intake\"] parse[\"Parse\"] enrich[\"Enrich\"] archive[(\"Archive\")]
    review([\"Review\"]) space index[\"Index\"] report{{\"Report\"}}
    intake -- \"audit\" --> archive
    review --> enrich
    intake --> report
    parse --> index
";

pub(crate) const C4_SETTINGS: &str = "---
config:
  c4:
    person_bg_color: \"#5b2a86\"
    person_border_color: \"#43206a\"
    container_bg_color: \"#1f7a6b\"
    container_border_color: \"#155a4f\"
    personFontSize: 16
    messageFontSize: 13
    c4ShapeMargin: 56
---
C4Container
    title Dispatch: left to right
    LAYOUT_LEFT_RIGHT()
    AddRelTag(\"push\", $lineStyle=DottedLine(), $lineThickness=\"2\", $legendText=\"push message\")
    Person(rider, \"Rider\", \"Books a ride.\")
    System_Boundary(dispatch, \"Dispatch\") {
        Container(app, \"Rider app\", \"Mobile app: Swift\", \"Requests rides.\")
        Container(match, \"Matcher\", \"Go\", \"Pairs riders and drivers.\")
        Container(push, \"Push sender\", \"Node.js\")
    }
    Container_Ext(driver, \"Driver app\", \"Mobile app: Kotlin\", \"Takes the job.\")
    Rel(rider, app, \"Requests a ride\")
    Rel(app, match, \"Asks for a driver\", \"gRPC\")
    Rel(match, push, \"Hands the offer to\")
    Rel(push, driver, \"Offers the job\", \"APNs/FCM\", $tags=\"push\")
    Rel_Back(rider, app, \"Shows the driver\")
    Lay_D(app, push)
    UpdateBoundaryStyle(dispatch, $borderColor=\"#1f7a6b\", $fontColor=\"#1f7a6b\")
";

pub(crate) const ARCHITECTURE_STYLED: &str = "---
config:
  architecture:
    iconSize: 64
    fontSize: 14
    nodeSeparation: 60
  themeVariables:
    archEdgeColor: \"#2f7d5b\"
    archEdgeArrowColor: \"#c2410c\"
    archEdgeWidth: 2
    archGroupBorderColor: \"#2f7d5b\"
---
architecture-beta
    group books(database)[Books]
    service gw(internet)[Gateway]
    service api \"API\"[Core API]
    service ledger(database)[Ledger] in books
    service reports \"PDF\"[Reports] in books
    gw:R --> L:api
    api:R --> L:ledger
    ledger:B --> T:reports
";

pub(crate) const PACKET_STYLED: &str = "---
title: Instruction word
config:
  packet:
    bitsPerRow: 16
    rowHeight: 38
    bitWidth: 30
    paddingX: 4
    paddingY: 6
  themeVariables:
    packet:
      blockFillColor: \"#fff3d6\"
      blockStrokeColor: \"#b07a1a\"
      labelColor: \"#5a3a00\"
      startByteColor: \"#b07a1a\"
      titleColor: \"#8a5a00\"
---
packet
    0-5: \"Opcode\"
    6-15: \"Operand\"
    16-19: \"Flags\"
    20-31: \"Offset\"
";
