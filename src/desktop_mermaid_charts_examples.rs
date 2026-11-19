//! mm-charts slice: one example of each type this slice draws, each with
//! the labels a reader should find drawn, and harder variants for review.

/// (name, source, labels that must be drawn).
pub(crate) const CHARTS: [(&str, &str, &[&str]); 8] = [
    (
        "kanban",
        KANBAN,
        &["Backlog", "In progress", "Offline sync", "NL-412", "Omar"],
    ),
    ("radar", RADAR, &["Laptop comparison", "Battery", "Air 13"]),
    ("treemap", TREEMAP, &["Home", "Rent", "$1,450", "Groceries"]),
    (
        "venn",
        VENN,
        &["Reading", "Writing", "Summaries", "Insight"],
    ),
    (
        "ishikawa",
        ISHIKAWA,
        &[
            "Late deliveries",
            "People",
            "New drivers",
            "Unfamiliar routes",
        ],
    ),
    (
        "wardley",
        WARDLEY,
        &["Neighbourhood bakery", "Customer", "Fresh bread", "Genesis"],
    ),
    (
        "cynefin",
        CYNEFIN,
        &["Complex", "Clear", "Early customer pilots", "Complacency"],
    ),
    (
        "treeview",
        TREEVIEW,
        &["note-lab/", "kanban.rs", "entry point"],
    ),
];

/// Every example above plus harder layouts, for review shots and SVGs.
pub(crate) const REVIEW: [(&str, &str, &[&str]); 24] = [
    CHARTS[0],
    CHARTS[1],
    CHARTS[2],
    CHARTS[3],
    CHARTS[4],
    CHARTS[5],
    CHARTS[6],
    CHARTS[7],
    ("kanban-plain", KANBAN_PLAIN, &[]),
    ("radar-circle", RADAR_CIRCLE, &[]),
    ("treemap-deep", TREEMAP_DEEP, &[]),
    ("venn-two", VENN_TWO, &[]),
    ("venn-four", VENN_FOUR, &[]),
    ("wardley-full", WARDLEY_FULL, &[]),
    ("cynefin-moves", CYNEFIN_MOVES, &[]),
    ("treeview-boxed", TREEVIEW_BOXED, &[]),
    ("kanban-config", KANBAN_CONFIG, &["Ideas", "Shipped"]),
    ("radar-styled", RADAR_STYLED, &["Season", "Rain"]),
    ("treemap-styled", TREEMAP_STYLED, &["Fleet", "+$4,200.00"]),
    ("venn-three", VENN_THREE, &["Core", "Dashboards"]),
    ("ishikawa-padded", ISHIKAWA_PADDED, &["Slow start-up"]),
    ("wardley-grid", WARDLEY_GRID, &["Tea stall"]),
    ("cynefin-styled", CYNEFIN_STYLED, &["Complex"]),
    (
        "treeview-classes",
        TREEVIEW_CLASSES,
        &["Makefile", "[material:rust]"],
    ),
];

pub(crate) const KANBAN: &str = "---
config:
  kanban:
    ticketBaseUrl: 'https://tracker.example.org/browse/#TICKET#'
---
kanban
  backlog[Backlog]
    k1[Sketch the onboarding tour]@{ assigned: 'Rana', priority: 'Low' }
    k2[Draft the pricing page copy]
  doing[In progress]
    k3[Offline sync for notebooks]@{ ticket: NL-412, assigned: 'Omar', priority: 'Very High' }
    k4[Export diagrams to PDF with every type and its labels]@{ ticket: NL-398, priority: 'High' }
  review[Review]
    k5[Keyboard map for Vim mode]@{ assigned: 'Lena', priority: 'Very Low' }
  done[Done]
    k6[Search as you type]@{ ticket: NL-377, assigned: 'Rana' }
    k7[Pinned notes]
";

pub(crate) const RADAR: &str = "radar-beta
  title Laptop comparison
  axis bat[\"Battery\"], cpu[\"Speed\"], scr[\"Screen\"]
  axis wt[\"Weight\"], port[\"Ports\"], price[\"Price\"]
  curve air[\"Air 13\"]{9, 6, 7, 9, 4, 7}
  curve pro[\"Pro 14\"]{7, 9, 9, 6, 8, 4}
  curve flex[\"Flex 15\"]{ cpu: 5, bat: 6, scr: 6, wt: 5, port: 9, price: 9 }
  max 10
  min 0
  ticks 5
  graticule polygon
  showLegend true
";

pub(crate) const TREEMAP: &str = "---
config:
  treemap:
    valueFormat: '$0,0'
---
treemap-beta
\"Home\"
    \"Rent\": 1450
    \"Utilities\": 210
    \"Internet\": 60
\"Food\"
    \"Groceries\": 520
    \"Eating out\": 180:::treat
\"Travel\"
    \"Transit pass\": 95
    \"Car share\": 70
    \"Weekend trips\": 240
\"Savings\": 600:::save
classDef treat fill:#f6c26b,stroke:#b07818,color:#3a2400
classDef save fill:#9fd8b4,stroke:#2e8b57
";

pub(crate) const VENN: &str = "venn-beta
  title Where good notes come from
  set Read[\"Reading\"]:30
    text R1[\"Books\"]
    text R2[\"Papers\"]
  set Write[\"Writing\"]:26
  set Talk[\"Talking\"]:18
    text T1[\"Meetups\"]
  union Read,Write[\"Summaries\"]:8
  union Write,Talk[\"Drafts\"]:5
  union Read,Talk[\"Debates\"]:4
  union Read,Write,Talk[\"Insight\"]:2
  style Talk fill:#e8749a,fill-opacity:0.3
";

pub(crate) const ISHIKAWA: &str = "ishikawa-beta
    Late deliveries
    People
        Short-staffed weekends
        New drivers
            Unfamiliar routes
            No ride-along
    Process
        Manual order entry
            Typos in addresses
        No cut-off time
    Tools
        Old route planner
        Patchy scanner coverage
    Suppliers
        Packaging arrives late
    Environment
        Winter roads
        City centre traffic
";

pub(crate) const WARDLEY: &str = "wardley-beta
title Neighbourhood bakery
anchor Customer [0.95, 0.62]
component Fresh bread [0.80, 0.55]
component Recipes [0.62, 0.22] (build)
component Ovens [0.45, 0.62] (buy) (inertia)
component Flour supply [0.30, 0.82] (outsource)
component Electricity [0.10, 0.92] (market)
component Delivery app [0.70, 0.40] label [-96, -12]
Customer -> Fresh bread
Customer -> Delivery app
Fresh bread -> Recipes
Fresh bread -> Ovens
Ovens -> Electricity
Fresh bread +> Flour supply
Delivery app -.-> Fresh bread
evolve Recipes 0.42
note \"Sourdough is our edge\" [0.55, 0.05]
";

pub(crate) const CYNEFIN: &str = "cynefin-beta
title Running a product launch
complex
  \"Pick the launch message\"
  \"Early customer pilots\"
complicated
  \"Load testing plan\"
  \"Pricing model review\"
clear
  \"Publish release notes\"
  \"Run the checklist\"
chaotic
  \"Outage on launch day\"
confusion
  \"Who owns support?\"
complex --> complicated : \"Pattern found\"
clear --> chaotic : \"Complacency\"
chaotic --> complex : \"Stabilised\"
";

pub(crate) const TREEVIEW: &str = "---
config:
  treeView:
    showIcons: true
---
treeView-beta
    note-lab/
        src/
            main.rs ## entry point
            mermaid/
                kanban.rs :::highlight
                radar.rs icon(logos:rust)
        docs/
            guide.md
        Cargo.toml ## manifest
        README.md
";

// ---------------------------------------------------------------- review

pub(crate) const KANBAN_PLAIN: &str = "kanban
  Todo
    [Write the release notes]
    docs[Update the guide for the new export menu]@{ assigned: 'Mira' }
  [Waiting]
  id9[Shipped]
    id8[Fix the caret jump after undo]@{ ticket: NL-201, assigned: 'Sam', priority: 'High' }
";

pub(crate) const RADAR_CIRCLE: &str = "---
title: Team skills
---
radar-beta
  axis ux[\"Design\"], fe[\"Front end\"], be[\"Back end\"], ops[\"Operations\"], qa[\"Testing\"]
  curve a[\"Ana\"]{80, 70, 40, 30, 60}, b[\"Ben\"]{30, 50, 90, 70, 50}
  curve c{ qa: 90, ops: 40, be: 50, fe: 60, ux: 45 }
  graticule circle
  ticks 4
";

pub(crate) const TREEMAP_DEEP: &str = "treemap-beta
\"Platform\"
    \"Desktop\"
        \"Editor\": 42
        \"Read view\": 30
        \"Diagrams\": 26
        \"PDF export\": 18
        \"Vim keys\": 6
    \"Storage\"
        \"Index\": 20
        \"Sync\": 12
        \"History\": 8
\"Docs\"
    \"Guide\": 14
    \"Reference\": 9
\"A very long leaf name that will not fit in a small cell\": 3
";

pub(crate) const VENN_TWO: &str = "venn-beta
  set Cats
  set Dogs
  union Cats,Dogs[\"Both\"]
";

pub(crate) const VENN_FOUR: &str = "venn-beta
  title Four teams
  set A[\"Design\"]:20
  set B[\"Build\"]:20
  set C[\"Test\"]:16
  set D[\"Ship\"]:12
  union A,B[\"Prototype\"]:5
  union B,C[\"CI\"]:5
  union C,D[\"Release\"]:4
  union A,D:2
";

pub(crate) const WARDLEY_FULL: &str = "wardley-beta
title Online learning
size [1100, 800]
evolution Genesis / Concept -> Custom / Emerging -> Product / Converging -> Commodity / Accepted
anchor Learner [0.96, 0.55]
component \"Course site\" [0.82, 0.62] (build)
component \"Video player\" [0.66, 0.72] (buy)
component \"Live classes\" [0.70, 0.30] label [-110, -10]
component \"Hosting\" [0.30, 0.86] (outsource)
component \"Power\" [0.08, 0.95] (market)
component \"Grading engine\" [0.48, 0.25] (inertia)
Learner -> \"Course site\"
\"Course site\" -> \"Video player\"
\"Course site\" -> \"Live classes\"; scheduling
\"Video player\" +'streams'> Hosting
\"Live classes\" +<> Hosting
\"Grading engine\" +< \"Course site\"
Hosting -> Power
evolve \"Grading engine\" 0.55
\"Live classes\" -.- (0.45, 0.72)
pipeline Hosting {
  component \"Own racks\" [0.55]
  component \"Rented VMs\" [0.72]
  component \"Serverless\" [0.92]
}
annotations [0.20, 0.03]
annotation 1,[0.43, 0.20] \"Hard to change\"
annotation 2,[[0.76, 0.26],[0.61, 0.76]] \"Teaching core\"
accelerator \"AI tutors\" [0.58, 0.46]
deaccelerator \"Exam rules\" [0.40, 0.42]
note \"Most value sits here\" [0.90, 0.14]
";

pub(crate) const CYNEFIN_MOVES: &str = "---
config:
  cynefin:
    showDomainDescriptions: false
---
cynefin-beta
complex
  \"Discovery work\"
complicated
  \"Capacity planning with a long item name that wraps\"
clear
  \"Routine releases\"
chaotic
  \"Security breach\"
  \"Data loss\"
confusion
  \"One\"
  \"Two\"
  \"Three\"
  \"Four\"
  \"Five\"
complex --> complicated : \"Pattern\"
complicated --> clear : \"Codified\"
clear --> chaotic : \"Complacency\"
chaotic --> complex : \"Stabilised\"
complex --> clear
clear --> complex : \"Re-think\"
";

pub(crate) const TREEVIEW_BOXED: &str = "treeView-beta
├── packages/
│   ├── core/
│   │   ├── lib.rs ## public API
│   │   └── parse.rs :::highlight
│   └── app/
│       └── main.rs
├── .env ## local settings
└── README.md
";

pub(crate) const KANBAN_CONFIG: &str = "---
config:
  kanban:
    padding: 4
    sectionWidth: 170
  themeVariables:
    cScale0: '#7c5cd6'
    cScale1: '#d0832a'
---
kanban
  ideas[Ideas]
    i1[Dark mode for exported pages]@{ priority: 'Low' }
  build[Build]
    b1[Tables in Live Preview]@{ assigned: 'Ines', priority: 'High' }
  shipped[Shipped]
    s1[Faster search]@{ ticket: NL-90 }
";

pub(crate) const RADAR_STYLED: &str = "---
config:
  radar:
    width: 500
    height: 500
    marginTop: 30
    axisScaleFactor: 1.1
    axisLabelFactor: 1.12
    curveTension: 0.3
  themeVariables:
    fontSize: 20px
    titleColor: '#8a3ffc'
    radar:
      axisColor: '#5a6b85'
      axisStrokeWidth: 1.5
      axisLabelFontSize: 14px
      curveOpacity: 0.5
      curveStrokeWidth: 3
      graticuleColor: '#7a8aa0'
      graticuleOpacity: 0.35
      graticuleStrokeWidth: 1
      legendBoxSize: 14
      legendFontSize: 15px
---
radar-beta
  title Season
  axis sun[\"Sun\"], rain[\"Rain\"], wind[\"Wind\"], frost[\"Frost\"], fog[\"Fog\"]
  curve s[\"Spring\"]{6, 7, 6, 2, 4}
  curve a[\"Autumn\"]{4, 8, 8, 3, 7}
  max 10
";

pub(crate) const TREEMAP_STYLED: &str = "---
config:
  treemap:
    valueFormat: '+$,.2f'
    padding: 18
    diagramPadding: 20
    borderWidth: 2
    labelFontSize: 15
    valueFontSize: 11
  themeVariables:
    cScale0: '#2f7d6d'
    cScale1: '#c2562f'
    cScaleLabel0: '#123c34'
---
treemap-beta
\"Fleet\"
    \"Vans\": 4200
    \"Bikes\": 1300
\"Depots\"
    \"North\": 2600
    \"South\": 1900
";

pub(crate) const VENN_THREE: &str = "venn-beta
  title Exact overlaps
  set A[\"Maps\"]:40
  set B[\"Charts\"]:30
  set C[\"Tables\"]:24
  union A,B[\"Dashboards\"]:10
  union B,C[\"Reports\"]:8
  union A,C[\"Atlases\"]:7
  union A,B,C[\"Core\"]:3
";

pub(crate) const ISHIKAWA_PADDED: &str = "---
config:
  ishikawa:
    diagramPadding: 40
---
ishikawa-beta
    Slow start-up
    Disk
        Cold cache
    Code
        Eager indexing
        Large fonts loaded twice
";

pub(crate) const WARDLEY_GRID: &str = "---
config:
  wardley-beta:
    width: 800
    height: 500
    nodeRadius: 8
    nodeLabelOffset: 10
    axisFontSize: 14
    labelFontSize: 12
    showGrid: true
---
wardley-beta
title Tea stall
anchor Passer-by [0.95, 0.5]
component Cup of tea [0.8, 0.45]
component Water [0.55, 0.75]
component Gas stove [0.35, 0.6]
Passer-by -> Cup of tea
Cup of tea -> Water
Cup of tea -> Gas stove
";

pub(crate) const CYNEFIN_STYLED: &str = "---
config:
  cynefin:
    width: 700
    height: 520
    padding: 24
    seed: 7
    boundaryAmplitude: 14
  themeVariables:
    cynefin:
      complexBg: '#e8e0f7'
      complicatedBg: '#dde7f7'
      chaoticBg: '#f7dfe1'
      clearBg: '#dff1e7'
      confusionBg: '#f4f4f6'
      boundaryColor: '#59667a'
      boundaryWidth: 2
      cliffColor: '#b3261e'
      cliffWidth: 4
      arrowColor: '#1d6fd6'
      arrowWidth: 2
      labelColor: '#3b2a6e'
      domainFontSize: 18px
      itemFontSize: 14px
---
cynefin-beta
complex
  \"Try two pilots\"
clear
  \"Weekly report\"
complex --> clear : \"Settled\"
";

pub(crate) const TREEVIEW_CLASSES: &str = "---
config:
  treeView:
    showIcons: true
    defaultIconPack: material
    lineThickness: 2
    extensionIcons:
      .rs: rust
      .lock: none
  themeVariables:
    treeView:
      iconColor: '#4a6fa5'
      highlightBg: 'rgba(30, 150, 134, 0.18)'
      highlightStroke: '#1e9686'
---
treeView-beta
    app/
        main.rs :::highlight
        Cargo.lock
        Makefile :::build
    classDef build fill:#fde8c8,stroke:#d08020,color:#3a2400
";
