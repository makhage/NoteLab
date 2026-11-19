//! mm-polish: harder examples of the existing types (configuration,
//! themes, formatted labels, every flowchart shape and the newer options of
//! each type), for tests and review shots, each with labels a reader should
//! find drawn (plain text, without formatting). All content is original.

/// (name, source, labels that must be drawn).
pub(crate) const POLISH: [(&str, &str, &[&str]); 40] = [
    // fin-polish: the last gaps.
    ("fin-gantt-theme", FIN_GANTT, &["Survey", "Pour"]),
    ("fin-curves", FIN_CURVES, &["Basis", "Step"]),
    ("fin-folded", FIN_FOLDED, &["Storage", "nodes"]),
    ("fin-neo", FIN_NEO, &["Soft", "Card"]),
    ("fin-quadrant-theme", FIN_QUADRANT, &["Keep", "Ideas"]),
    ("fin-pie-theme", FIN_PIE, &["Rent", "Food"]),
    ("fin-sequence-theme", FIN_SEQUENCE, &["Client", "1.5"]),
    // fin2: the stragglers.
    ("fin2-fonts", FIN2_FONTS, &["Chalk", "Board"]),
    ("fin2-sequence-fonts", FIN2_SEQUENCE, &["Alice", "Careful"]),
    ("fin2-c4-options", FIN2_C4, &["Customer", "Shop"]),
    ("fin2-xy-options", FIN2_XY, &["Sales", "Month"]),
    ("fin2-state-options", FIN2_STATE, &["Idle", "Busy"]),
    ("fin2-class-options", FIN2_CLASS, &["Order", "Line"]),
    ("fin2-requirement-options", FIN2_REQUIREMENT, &["load"]),
    ("fin2-journey-options", FIN2_JOURNEY, &["Order", "Pay"]),
    ("fin2-timeline-options", FIN2_TIMELINE, &["2023", "Launch"]),
    ("fin2-gantt-title", FIN2_GANTT, &["Plan", "Design"]),
    ("fin2-wide", FIN2_WIDE, &["Start", "Finish"]),
    ("flowchart-dense", DENSE, &["Intake", "Triage", "Archive"]),
    ("flowchart-groups", GROUPS, &["Web", "Billing", "Mail"]),
    (
        "flowchart-shapes",
        SHAPES,
        &["Bucket", "Cloud", "Folder", "Person"],
    ),
    (
        "flowchart-styles",
        STYLES,
        &["Plan", "bold", "Ship", "Retro"],
    ),
    ("flowchart-links", LINKS, &["Overview", "Roadmap"]),
    ("flowchart-icons", ICONS, &["Visitor", "Orders", "Photo"]),
    ("theme-forest", FOREST, &["Seed", "Sprout", "Tree"]),
    ("theme-dark", DARK_THEME, &["Night", "Stars"]),
    ("theme-base", BASE_THEME, &["Brand", "Accent"]),
    ("hand-drawn", HAND, &["Sketch", "Idea", "Ship"]),
    (
        "sequence-polish",
        SEQUENCE,
        &["Gateway", "Store", "Audit", "Worker"],
    ),
    ("er-polish", ER, &["Customer account", "ORDER", "places"]),
    ("gantt-compact", GANTT, &["Kickoff", "Design", "Freeze"]),
    ("git-polish", GIT, &["trunk", "feature", "v2.0"]),
    ("git-tb", GIT_TB, &["main", "fix"]),
    ("class-styles", CLASS, &["Account", "Ledger"]),
    ("state-styles", STATE, &["Idle", "Busy"]),
    ("mindmap-icons", MINDMAP, &["Trip", "Flights", "Hotels"]),
    ("charts-polish", QUADRANT, &["Alpha", "Beta"]),
    ("xy-horizontal", XY, &["Q1", "Q4"]),
    ("sankey-gradient", SANKEY, &["Solar", "Homes"]),
    ("timeline-single", TIMELINE, &["2021", "Launch"]),
];

pub(crate) const DENSE: &str = "flowchart TD
    In[Intake] --> Tr{Triage}
    Tr -->|bug| Bg[Bug queue]
    Tr -->|idea| Id[Idea board]
    Tr -->|question| Qa[Answer desk]
    Bg --> Fx[Fix] --> Rv[Review]
    Id --> Pl[Plan] --> Bd[Build] --> Rv
    Qa --> Dc[Docs]
    Rv -->|ok| Sh[Ship]
    Rv -->|changes| Fx
    Sh --> Nt[Notify]
    Dc --> Nt
    Pl --> Dc
    Sh --> Ar[Archive]
    Nt --> Ar
    Bg -.-> Dc
";

pub(crate) const GROUPS: &str = "flowchart TD
    subgraph front [Front end]
      W[Web] --> M[Mobile]
      W --> K[Kiosk]
    end
    subgraph back [Back end]
      A[Accounts]
      B[Billing]
      N[Mail]
    end
    W --> A
    W --> B
    W --> N
    M --> A
    K --> B
    M --> N
";

pub(crate) const SHAPES: &str = "flowchart LR
    a1@{ shape: rect, label: \"Process\" } ~~~ a2@{ shape: rounded, label: \"Event\" } ~~~ a3@{ shape: stadium, label: \"Terminal\" } ~~~ a4@{ shape: subproc, label: \"Subprocess\" } ~~~ a5@{ shape: cyl, label: \"Database\" } ~~~ a6@{ shape: circle, label: \"Start\" }
    b1@{ shape: diam, label: \"Decision\" } ~~~ b2@{ shape: hex, label: \"Prepare\" } ~~~ b3@{ shape: lean-r, label: \"Input\" } ~~~ b4@{ shape: lean-l, label: \"Output\" } ~~~ b5@{ shape: trap-b, label: \"Priority\" } ~~~ b6@{ shape: trap-t, label: \"Manual\" }
    c1@{ shape: dbl-circ, label: \"Stop\" } ~~~ c2@{ shape: text, label: \"Text block\" } ~~~ c3@{ shape: notch-rect, label: \"Card\" } ~~~ c4@{ shape: lin-rect, label: \"Lined\" } ~~~ c5@{ shape: sm-circ } ~~~ c6@{ shape: fr-circ }
    d1@{ shape: fork } ~~~ d2@{ shape: hourglass, label: \"Collate\" } ~~~ d3@{ shape: brace, label: \"A comment\" } ~~~ d4@{ shape: brace-r, label: \"Right note\" } ~~~ d5@{ shape: braces, label: \"Both sides\" } ~~~ d6@{ shape: bolt, label: \"Link\" }
    e1@{ shape: doc, label: \"Document\" } ~~~ e2@{ shape: delay, label: \"Delay\" } ~~~ e3@{ shape: das, label: \"Direct access\" } ~~~ e4@{ shape: lin-cyl, label: \"Disk\" } ~~~ e5@{ shape: curv-trap, label: \"Display\" } ~~~ e6@{ shape: div-rect, label: \"Divided\" }
    f1@{ shape: tri, label: \"Extract\" } ~~~ f2@{ shape: win-pane, label: \"Storage\" } ~~~ f3@{ shape: f-circ } ~~~ f4@{ shape: lin-doc, label: \"Lined doc\" } ~~~ f5@{ shape: notch-pent, label: \"Loop limit\" } ~~~ f6@{ shape: flip-tri, label: \"Manual file\" }
    g1@{ shape: sl-rect, label: \"Manual input\" } ~~~ g2@{ shape: docs, label: \"Documents\" } ~~~ g3@{ shape: st-rect, label: \"Processes\" } ~~~ g4@{ shape: flag, label: \"Paper tape\" } ~~~ g5@{ shape: bow-rect, label: \"Stored data\" } ~~~ g6@{ shape: cross-circ, label: \"Summary\" }
    h1@{ shape: tag-doc, label: \"Tagged doc\" } ~~~ h2@{ shape: tag-rect, label: \"Tagged\" } ~~~ h3@{ shape: bang, label: \"Bang\" } ~~~ h4@{ shape: cloud, label: \"Cloud\" } ~~~ h5@{ shape: bucket, label: \"Bucket\" } ~~~ h6@{ shape: folder, label: \"Folder\" }
    i1@{ shape: browser, label: \"Browser\" } ~~~ i2@{ shape: console, label: \"Console\" } ~~~ i3@{ shape: person, label: \"Person\" } ~~~ i4@{ shape: datastore, label: \"Data store\" } ~~~ i5@{ shape: odd, label: \"Odd\" } ~~~ i6@{ shape: hourglass }
";

pub(crate) const STYLES: &str = "---
title: Release train
config:
  flowchart:
    curve: linear
---
flowchart LR
    classDef default fill:#eef6ff,stroke:#4a7bd0
    classDef hot fill:#ffe1d6,stroke:#d0502a,stroke-width:3px,color:#5a1a08
    classDef late stroke-dasharray:6 4
    A[Plan]:::hot e1@--> B[\"`**bold** and _italic_ markdown text that wraps`\"]
    B <--> C[Build<br>and <b>test</b>]
    C o--o D[Stage]
    D x--x E[Ship]
    E ---> F(Retro)
    A -.-> F
    A ==> C
    e1@{ animate: true }
    class F late
    style E stroke-width:4px,stroke:#2a9d6a
    linkStyle 3 stroke:#d0502a,stroke-width:3px
    linkStyle 5 stroke:#8a5ad0,stroke-dasharray:3 3
    subgraph ops [Operations]:::hot
      G[On call] --> H[Pager]
    end
    E --> G
";

pub(crate) const LINKS: &str = "flowchart TD
    A[Overview] --> B[Roadmap]
    A --> C[Not a link]
    class A,B internal-link;
";

pub(crate) const ICONS: &str = "flowchart LR
    U@{ icon: \"fa:user\", form: \"circle\", label: \"Visitor\", pos: \"b\" } --> S[fa:fa-server Web server]
    S --> D@{ icon: \"fa:database\", form: \"square\", label: \"Orders\" }
    S --> P@{ img: \"https://example.invalid/photo.png\", label: \"Photo\", w: 90, h: 60 }
    S --> X@{ icon: \"fa:github\", form: \"rounded\" }
    S --> Q[fa:fa-cog Settings and fa:fa-envelope mail]
";

pub(crate) const FOREST: &str = "---
config:
  theme: forest
---
flowchart LR
    A[Seed] --> B(Sprout) --> C{{Tree}}
    B --> D[(Roots)]
    subgraph wood [Woodland]
      C
    end
";

pub(crate) const DARK_THEME: &str = "%%{init: {'theme': 'dark'}}%%
flowchart TD
    A[Night] --> B((Stars))
    A --> C[Moon]
";

pub(crate) const BASE_THEME: &str = "%%{
  init: {
    'theme': 'base',
    'themeVariables': {
      'primaryColor': '#ffd6e8',
      'primaryTextColor': '#3b0a24',
      'primaryBorderColor': '#c2185b',
      'lineColor': '#c2185b',
      'tertiaryColor': '#fff4f9'
    }
  }
}%%
flowchart LR
    A[Brand] --> B[Accent] --> C[Tone]
    subgraph g [Group]
      C
    end
";

pub(crate) const HAND: &str = "---
config:
  look: handDrawn
---
flowchart LR
    A[Sketch] --> B{Idea?}
    B -->|yes| C([Ship])
    B -->|no| D[(Notes)]
";

pub(crate) const SEQUENCE: &str = "sequenceDiagram
    box rgba(120, 170, 255, 0.18) Front
      actor U as Visitor
      participant G@{ \"type\": \"boundary\", \"alias\": \"Gateway\" }
    end
    participant C@{ \"type\": \"control\" }
    participant S@{ \"type\": \"database\", \"alias\": \"Store\" }
    participant Q@{ \"type\": \"queue\", \"alias\": \"Jobs\" }
    participant E@{ \"type\": \"entity\", \"alias\": \"Audit\" }
    participant K@{ \"type\": \"collections\", \"alias\": \"Logs\" }
    U->>G: open page
    G->>+C: route
    C-|\\S: query (half arrow)
    S--//C: rows
    C<<->>E: record
    create participant W as Worker
    C->>W: spawn
    W-)Q: enqueue
    W->>()K: write
    destroy W
    W-->>C: done
    C-->>-G: page #9829; ready
";

pub(crate) const ER: &str = "erDiagram
    direction LR
    CUSTOMER[\"Customer account\"] only one to zero or more ORDER : places
    ORDER one or more optionally to 1+ LINE : contains
    ORDER {
        int id PK
        int customer_id PK, FK \"owner\"
        string? note
    }
    classDef big fill:#fde8c8,stroke:#c07a12
    class ORDER big
    LINE:::small
    style CUSTOMER stroke:#2a6ad0
";

pub(crate) const GANTT: &str = "---
displayMode: compact
config:
  gantt:
    topAxis: true
---
gantt
    dateFormat YYYY-MM-DD
    weekday monday
    inclusiveEndDates
    todayMarker stroke-width:3px,stroke:#2a9d6a,opacity:0.6
    section Plan
    Kickoff      :milestone, k1, 2025-03-03, 0d
    Research     :r1, 2025-03-03, 2025-03-07
    Interviews   :r2, 2025-03-10, 4d
    section Make
    Design       :active, d1, after r1, 6d
    Prototype    :p1, after r2, 5d
    Freeze       :vert, f1, 2025-03-19, 0d
    Build        :crit, b1, after d1, 8d
    click b1 href \"https://example.invalid\"
";

pub(crate) const GIT: &str = "---
config:
  gitGraph:
    mainBranchName: trunk
    parallelCommits: true
---
gitGraph
    commit
    commit tag: \"v1.0\"
    branch feature order: 2
    commit
    commit type: HIGHLIGHT
    checkout trunk
    branch hotfix order: 1
    commit type: REVERSE
    switch trunk
    merge hotfix
    merge feature tag: \"v2.0\"
    commit
";

pub(crate) const GIT_TB: &str = "gitGraph TB:
    commit id: \"init\"
    branch fix
    commit id: \"patch\"
    checkout main
    commit id: \"docs\"
    merge fix id: \"merged\" tag: \"v1.1\"
";

pub(crate) const CLASS: &str = "classDiagram
    direction LR
    class Account[\"Account holder\"] {
        +String name
        +deposit(amount) bool
        +audit()$
        +rate()*
    }
    class Ledger
    Account --> Ledger : writes
    note for Ledger \"Kept for seven years\"
    classDef warm fill:#fff0d6,stroke:#c98a1b
    cssClass \"Ledger\" warm
    style Account stroke:#3a6fd8,stroke-width:2px
";

pub(crate) const STATE: &str = "stateDiagram-v2
    direction LR
    classDef busy fill:#ffe0e0,stroke:#c03030
    [*] --> Idle
    Idle --> Busy : job
    Busy --> Idle : done
    class Busy busy
";

pub(crate) const MINDMAP: &str = "mindmap
  root((Trip))
    Flights
    ::icon(fa fa-plane)
      Window seat
    Hotels
    ::icon(fa fa-building)
      ::icon(fa fa-star)
    Budget :::warm
    ::icon(fa fa-wallet)
    `**Packing** list`
";

pub(crate) const QUADRANT: &str = "quadrantChart
    title Bets
    x-axis Low effort --> High effort
    y-axis Low value --> High value
    quadrant-1 Plan
    quadrant-2 Do now
    quadrant-3 Drop
    quadrant-4 Delegate
    classDef strong color: #c2185b, radius: 10, stroke-color: #5a0b2b, stroke-width: 3px
    Alpha:::strong: [0.2, 0.8]
    Beta: [0.7, 0.3] radius: 8, color: #1e88e5, stroke-color: #0d47a1, stroke-width: 2px
    Gamma: [0.6, 0.7]
";

pub(crate) const XY: &str = "---
config:
  xyChart:
    chartOrientation: horizontal
    width: 520
    height: 260
---
xychart-beta
    title \"Revenue\"
    x-axis [Q1, Q2, Q3, Q4]
    y-axis \"k\" 0 --> 50
    bar [12, 30, 22, 41]
    line [10, 25, 28, 38]
";

pub(crate) const SANKEY: &str = "---
config:
  sankey:
    showValues: false
    linkColor: gradient
---
sankey-beta
Solar,Grid,40
Wind,Grid,30
Grid,Homes,45
Grid,Industry,25
";

pub(crate) const TIMELINE: &str = "---
config:
  timeline:
    disableMulticolor: true
---
timeline
    title Product
    section Early
      2021 : Idea : Prototype
      2022 : Launch
    section Growth
      2023 : Teams
      2024 : Global
";

pub(crate) const FIN_GANTT: &str = "%%{init: {'theme': 'base', 'themeVariables': {'taskBkgColor': '#cfe8ff', 'taskBorderColor': '#2f6fb0', 'critBkgColor': '#ffd5d5', 'critBorderColor': '#c03030', 'doneTaskBkgColor': '#dcdcdc', 'sectionBkgColor': '#f6f9ff', 'altSectionBkgColor': '#fffaf2', 'gridColor': '#c8d2e0', 'todayLineColor': '#2a9d6a', 'excludeBkgColor': '#eeeeee'}, 'gantt': {'barHeight': 24, 'barGap': 6}}}%%
gantt
    dateFormat YYYY-MM-DD
    excludes weekends
    section Site
    Survey      :done, s1, 2025-03-03, 3d
    Clearing    :active, s2, after s1, 4d
    section Build
    Pour        :crit, b1, after s2, 3d
    Frame       :b2, after b1, 5d
";

pub(crate) const FIN_CURVES: &str = "---
config:
  flowchart:
    curve: basis
---
flowchart TD
    A[Basis] --> B[Left] & C[Right]
    B --> D[Join]
    C --> D
    D e1@--> E[Step]
    E --> F[End]
    e1@{ curve: stepAfter }
";

pub(crate) const FIN_FOLDED: &str = "flowchart LR
    App[Web app] --> Api[API]
    subgraph store@{ view: collapsed } [Storage]
      Db[(Orders)]
      Cache[(Cache)]
      Files[Files]
    end
    Api --> Db
    Api --> Cache
    Files --> Report[Report]
";

pub(crate) const FIN_NEO: &str = "---
config:
  look: neo
---
flowchart LR
    A[Soft] --> B(Card) --> C{Choice}
    C --> D[(Store)]
";

pub(crate) const FIN_QUADRANT: &str = "%%{init: {'themeVariables': {'quadrant1Fill': '#e8f5e9', 'quadrant2Fill': '#e3f2fd', 'quadrant3Fill': '#fff3e0', 'quadrant4Fill': '#fce4ec', 'quadrantPointFill': '#5e35b1', 'quadrantTitleFill': '#283593'}, 'quadrantChart': {'chartWidth': 420, 'chartHeight': 360, 'pointRadius': 6, 'xAxisPosition': 'top'}}}%%
quadrantChart
    title Ideas
    x-axis Cheap --> Costly
    y-axis Small --> Large
    quadrant-1 Plan
    quadrant-2 Keep
    quadrant-3 Skip
    quadrant-4 Maybe
    Alpha: [0.25, 0.7]
    Beta: [0.7, 0.35]
";

pub(crate) const FIN_PIE: &str = "%%{init: {'themeVariables': {'pieOpacity': '0.8', 'pieStrokeColor': '#ffffff', 'pieStrokeWidth': '2px', 'pieOuterStrokeColor': '#455a64', 'pieOuterStrokeWidth': '2px', 'pieTitleTextSize': '22px', 'pieLegendTextSize': '15px', 'pie1': '#5c6bc0', 'pie2': '#26a69a', 'pie3': '#ffa726'}}}%%
pie title Monthly costs
    \"Rent\" : 50
    \"Food\" : 30
    \"Travel\" : 20
";

pub(crate) const FIN_SEQUENCE: &str = "%%{init: {'themeVariables': {'actorBkg': '#e8eaf6', 'actorBorder': '#3949ab', 'actorTextColor': '#1a237e', 'actorLineColor': '#9fa8da', 'signalColor': '#3949ab', 'signalTextColor': '#283593', 'labelBoxBkgColor': '#c5cae9', 'activationBkgColor': '#e8eaf6', 'sequenceNumberColor': '#ffffff'}, 'sequence': {'actorMargin': 70, 'messageMargin': 40}}}%%
sequenceDiagram
    autonumber 1.5 0.5
    participant C as Client
    participant S as Server
    C->>+S: ask
    loop retry
      S-->>C: wait
    end
    S-->>-C: answer
    S->>S: tidy up
";

// fin2: the stragglers.
pub(crate) const FIN2_FONTS: &str = "%%{init: {'fontFamily': 'Chalkduster, cursive'}}%%
flowchart LR
    A[Chalk] --> B[Board] --> C{Clean?}
    C -->|yes| D[Write]
";

pub(crate) const FIN2_SEQUENCE: &str = "%%{init: {'sequence': {'actorFontFamily': 'Chalkduster', 'noteFontFamily': 'Courier New', 'boxTextMargin': 14, 'wrap': true, 'wrapPadding': 40}}}%%
sequenceDiagram
    box Aqua Front
    participant A as Alice
    end
    participant B as Bob
    A->>B: A message long enough to wrap inside the narrower room
    Note right of B: Careful now
    B-->>A: Done
";

pub(crate) const FIN2_C4: &str = "%%{init: {'c4': {'personFontFamily': 'Chalkduster', 'boxMargin': 24, 'nextLinePaddingX': 90, 'wrapPadding': 30, 'c4ShapeInRow': 2}}}%%
C4Context
    Person(c, \"Customer\", \"Buys things now and then\")
    Person(s, \"Support\", \"Answers questions\")
    System(shop, \"Shop\", \"Takes orders and payments from everyone\")
    System(mail, \"Mail\")
";

pub(crate) const FIN2_XY: &str = "%%{init: {'xyChart': {'titleFontSize': 28, 'titlePadding': 24, 'xAxis': {'titleFontSize': 18, 'titlePadding': 16, 'tickWidth': 3, 'axisLineWidth': 3}, 'yAxis': {'titleFontSize': 18, 'titlePadding': 12, 'tickWidth': 2, 'axisLineWidth': 4}}}}%%
xychart-beta
    title \"Sales\"
    x-axis \"Month\" [Jan, Feb, Mar, Apr]
    y-axis \"Units\" 0 --> 100
    bar [30, 55, 70, 90]
    line [20, 45, 60, 85]
";

pub(crate) const FIN2_STATE: &str = "%%{init: {'state': {'forkWidth': 160, 'forkHeight': 12, 'sizeUnit': 8, 'padding': 16, 'noteMargin': 16, 'diagramPadding': 40}}}%%
stateDiagram-v2
    [*] --> Idle
    Idle --> f
    state f <<fork>>
    f --> Busy
    f --> Logging
    note right of Idle: Waits here
    Busy --> [*]
";

pub(crate) const FIN2_CLASS: &str = "%%{init: {'class': {'diagramPadding': 40}}}%%
classDiagram
    class Order:::thick {
      +id
      +total()
    }
    class Line
    Order --> Line
    classDef thick stroke-width:4px,stroke:#3949ab
";

pub(crate) const FIN2_REQUIREMENT: &str = "%%{init: {'requirement': {'rect_min_width': 320, 'rect_min_height': 240, 'rect_padding': 20}}}%%
requirementDiagram
    requirement load {
      id: 1
      text: handles the load
      risk: high
    }
    element tester {
      type: test
    }
    tester - verifies -> load
";

pub(crate) const FIN2_JOURNEY: &str = "%%{init: {'journey': {'taskFontSize': 18, 'taskFontFamily': 'Chalkduster', 'height': 90, 'leftMargin': 200, 'diagramMarginX': 120, 'diagramMarginY': 40}}}%%
journey
    title Shopping
    section Visit
      Order: 5: Me
      Pay: 3: Me, Bank
";

pub(crate) const FIN2_TIMELINE: &str = "%%{init: {'timeline': {'taskFontSize': 18, 'height': 80, 'padding': 14, 'diagramMarginY': 40}}}%%
timeline
    title Product
    2023 : Launch : Beta
    2024 : Growth
";

pub(crate) const FIN2_GANTT: &str = "---
config:
  gantt:
    titleTopMargin: 70
---
gantt
    title Plan
    dateFormat YYYY-MM-DD
    section Build
    Design :a1, 2025-03-01, 5d
    Code :after a1, 7d
";

pub(crate) const FIN2_WIDE: &str = "%%{init: {'flowchart': {'useMaxWidth': false}}}%%
flowchart LR
    A[Start] --> B[Collect the requirements] --> C[Sketch the screens] --> D[Build the first version] --> E[Test with people] --> F[Fix what they found] --> G[Finish]
";
