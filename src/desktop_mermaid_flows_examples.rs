//! One example of each mm-flows diagram type (use case, swimlanes, ZenUML,
//! event modeling, agentflow), each with labels a reader should find
//! drawn, plus harder layouts for review shots only. Original content.

/// (name, source, labels that must be drawn).
pub(crate) const FLOWS: [(&str, &str, &[&str]); 5] = [
    (
        "usecase",
        USECASE,
        &[
            "Library member",
            "Borrow a book",
            "Lending desk",
            "«include»",
        ],
    ),
    (
        "swimlanes",
        SWIMLANES,
        &["Customer", "Kitchen", "Place order", "In stock?"],
    ),
    (
        "zenuml",
        ZENUML,
        &["Shopper", "Orders", "place(cart)", "Stock"],
    ),
    (
        "eventmodeling",
        EVENTMODELING,
        &["Cart screen", "AddItem", "ItemAdded", "CartItems"],
    ),
    (
        "agentflow",
        AGENTFLOW,
        &["Trip brief", "Plan the route", "Weather API", "Planner"],
    ),
];

/// Harder layouts and the rest of the syntax, for review shots and tests.
pub(crate) const FLOWS_EXTRA: [(&str, &str, &[&str]); 10] = [
    (
        "usecase-settings",
        USECASE_SETTINGS,
        &["Reader", "Find a book", "Library app", "Archive"],
    ),
    (
        "swimlanes-styled",
        SWIMLANES_STYLED,
        &["Sales", "Ops", "Quote", "Ship"],
    ),
    (
        "agentflow-details",
        AGENTFLOW_DETAILS,
        &["Research", "Summarise", "Notes store", "Cite sources"],
    ),
    (
        "usecase-tb",
        USECASE_TB,
        &["Clinic", "Book a visit", "Patient record", "Reminder"],
    ),
    (
        "swimlanes-tb",
        SWIMLANES_TB,
        &["Author", "Editor", "Draft", "Approved?"],
    ),
    (
        "zenuml-fragments",
        ZENUML_FRAGMENTS,
        &["Checkout", "Bank", "charge(total)", "finally"],
    ),
    (
        "zenuml-more",
        ZENUML_MORE,
        &["Kiosk", "Payments", "«create» (order)", "par"],
    ),
    (
        "eventmodeling-namespaces",
        EVENTMODELING_NAMESPACES,
        &["Warehouse", "StockChanged", "RestockPlanner", "Shop"],
    ),
    (
        "agentflow-collapsed",
        AGENTFLOW_COLLAPSED,
        &["Intake", "Processing", "Publish", "Style guide"],
    ),
    (
        "usecase-plain",
        USECASE_PLAIN,
        &["Visitor", "Read article", "Comment"],
    ),
];

pub(crate) const USECASE: &str = "usecase-beta
direction LR
actor Member(\"Library member\")
actor Student
actor Librarian(\"Desk librarian\")@{ type: hollow } <<Staff>>
actor Catalogue(\"Catalogue system\")@{ type: awesome }
systemBoundary desk[\"Lending desk\"]@{ type: package }
  Borrow(\"Borrow a book\")
  Return(\"Return a book\")
  Renew(\"Renew a loan\")@{ business: true }
  Identify(\"Check membership\")
  Fee[Pay a late fee]
end
note for Renew \"Online or at the desk\"
Student --|> Member
Member --> Borrow
Member --> Return
Member -- \"online\" --> Renew
Librarian --> Return
Borrow ..> : include Identify
Fee ..> : extend Return
Borrow --> Catalogue
";

pub(crate) const USECASE_TB: &str = "usecase-beta
direction TB
actor Patient
actor Nurse@{ type: hollow }
actor Scheduler(\"Booking service\")@{ icon: \"fa:calendar\" }
systemBoundary clinic[\"Clinic\"]
  Book(\"Book a visit\")
  Cancel(\"Cancel a visit\")
  Remind(\"Send a reminder\")
end
Record(\"Patient record\")
json Reminder@{
  \"channel\": \"sms\",
  \"hours\": 24,
  \"sender\": { \"name\": \"Front desk\" }
}
Patient --> Book
Patient --o Cancel
Nurse --> Book
Book ..> : include Record
Remind ..> : extend Book
Remind --> Reminder
Book x-- Scheduler
classDef urgent fill:#fde2e2,stroke:#b3261e
class Cancel urgent
";

pub(crate) const USECASE_PLAIN: &str = "usecase-beta
actor Visitor
actor Writer@{ business: true }
\"Read article\"
Comment
Visitor --> Read_article
Visitor -- \"signed in\" --> Comment
Writer --> Comment
Comment ..> : include Read_article
";

pub(crate) const SWIMLANES: &str = "swimlane-beta LR
  subgraph customer [Customer]
    start([Hungry])
    order[Place order]
    eat((Eat))
  end
  subgraph counter [Counter]
    take[Take payment]
    serve[Hand over tray]
  end
  subgraph kitchen [Kitchen]
    check{In stock?}
    cook[Cook meal]
    sorry[Offer a swap]
  end
  start --> order
  order --> take
  take --> check
  check -->|yes| cook
  check -->|no| sorry
  sorry -.-> order
  cook ==> serve
  serve --> eat
";

pub(crate) const SWIMLANES_TB: &str = "swimlane-beta TB
  subgraph author [Author]
    draft[Draft]
    revise(Revise)
  end
  subgraph editor [Editor]
    review{Approved?}
    subgraph polish [Polish]
      copy[Copy edit]
      art[Pick art]
    end
  end
  subgraph Press
    print[[Print run]]
  end
  draft --> review
  review -->|no| revise
  revise --> review
  review -->|yes| copy
  copy --> art
  art --> print
  classDef hot fill:#fff2cc,stroke:#d6a500,color:#111
  class review hot
";

pub(crate) const ZENUML: &str = "zenuml
  title Placing an order
  @Actor Shopper
  @Boundary Web as \"Web shop\"
  Orders
  @Database Stock
  // The shopper confirms the cart
  Shopper->Web: Confirm cart
  Web.place(cart) {
    Orders.create(cart) {
      ok = Stock.reserve(items)
      if (ok) {
        return confirmed
      } else {
        Orders->Web: Out of stock
      }
    }
  }
";

pub(crate) const ZENUML_FRAGMENTS: &str = "zenuml
  title Paying for an order
  @Control Checkout
  @Entity Ledger
  @Queue Events
  Bank
  @Starter(Checkout)
  receipt = Bank.charge(total) {
    try {
      Ledger.write(entry)
    } catch (Timeout) {
      Bank->Checkout: retry later
    } finally {
      Events.publish(paid)
    }
  }
  while (items left) {
    Ledger.post(item)
    Events->Checkout: posted
  }
  Checkout->Ledger: close day
  @return Bank->Checkout: settled
";

pub(crate) const ZENUML_MORE: &str = "zenuml
  group Store {
    @Actor Guest
    Kiosk #FFEBE6
  }
  @EC2 Payments
  Guest->Kiosk: Order a coffee
  // The kiosk takes **every** order
  Kiosk.order(size) {
    ticket = new Ticket(order)
    opt (loyalty card) {
      Kiosk->Payments: apply points
    }
    par {
      Payments.charge(price)
      Ticket.print()
    }
    ref(Settle the bill, Kiosk, Payments)
    return ticket
  }
";

pub(crate) const USECASE_SETTINGS: &str = "---
config:
  usecase:
    actorFontSize: 15
    usecaseFontWeight: bold
    colorScheme: rotate
    nodeSpacing: 60
  themeVariables:
    usecaseIncludeLine: '#2f7d4f'
---
usecase-beta
actor Reader@{ icon: \"fa:user\" }
actor Archive(\"Archive service\")@{ icon: \"fa:database\" }
systemBoundary app[\"Library app\"]
  Find(\"Find a book\")
  Hold(\"Place a hold\")
  Login(\"Sign in\")
end
Reader live@---> Find
Reader --> Hold
Hold ..> : include Login
Find --> Archive
live@{ animation: fast }
style live stroke-width:2.5px
";

pub(crate) const SWIMLANES_STYLED: &str = "---
config:
  look: handDrawn
  theme: forest
  logLevel: warn
---
swimlane-beta LR
  subgraph sales [Sales]
    lead([Lead])
    quote[Quote]
  end
  subgraph ops [Ops]
    subgraph checks [Checks]
      credit{Credit ok?}
    end
    ship[[Ship]]
  end
  lead --> quote
  quote e1@--> credit
  credit -->|yes| ship
  credit o--o sales
  ship --> checks
  e1@{ animate: true }
";

pub(crate) const AGENTFLOW_DETAILS: &str = "---
config:
  agentflow:
    nodeSpacing: 60
  themeVariables:
    flowContainerStroke: '#8a5cd6'
---
agentflow LR
  flow team[\"Research\"]
    find[\"**Find** papers\"]@{ shape: task, labelType: markdown, description: \"Cite sources\", model: \"small-model\" }
    sum[\"Summarise\"]@{ shape: task, instruction: \"Three bullet points\", returns: \"Summary\", w: 150 }
  end
  store[\"Notes store\"]@{ shape: cyl, icon: \"fa:database\" }
  find go@--> sum
  sum keep@--> store
  go@{ animate: true }
  keep@{ curve: linear }
";

pub(crate) const EVENTMODELING: &str = "eventmodeling
tf 01 ui CartScreen { title: Cart screen }
tf 02 cmd AddItem [[AddItem01]]
tf 03 evt ItemAdded [[ItemAdded01]]
tf 04 rmo CartItems { items: list, total: number }
tf 05 ui CartScreen
tf 06 cmd Checkout
tf 07 evt CartCheckedOut

data AddItem01 {
  item: 'kettle'
  price: 24.5
}
data ItemAdded01 {
  item: string
  price: number
}
";

pub(crate) const EVENTMODELING_NAMESPACES: &str = "eventmodeling
rf 01 evt Warehouse.StockChanged { sku: string, level: number }
tf 02 pcr RestockPlanner
tf 03 cmd PlanRestock
tf 04 evt Shop.RestockPlanned
tf 05 rmo Shop.Availability ->> 01
rf 06 evt Shop.PriceChanged
tf 07 ui Shop.ProductPage ->> 05
";

pub(crate) const AGENTFLOW: &str = "agentflow TB
  brief[\"Trip brief\"]@{ shape: input, value: \"3 days in Porto\" }
  connector weather[\"Weather API\"]
  weather@{ protocol: \"http\", endpoint: \"https://weather.example/v1\" }
  flow planner[\"Planner\"]
    route[\"Plan the route\"]@{ shape: task }
    forecast[\"Get forecast\"]@{ shape: tool, connectorRef: \"weather.daily\" }
    fits[\"Fits the weather?\"]@{ shape: decision }
    guide[\"Travel notes\"]@{ shape: refdoc }
  end
  book[\"Book stays\"]@{ shape: action }
  brief --> planner
  route --> forecast --> fits
  route -.- guide
  fits -- yes --> book
  fits -- no --> route
  book --x brief
";

pub(crate) const AGENTFLOW_COLLAPSED: &str = "agentflow LR
  flow intake[\"Intake\"]
    files[\"Upload files\"]@{ shape: input }
  end
  flow processing[\"Processing\"]
    clean[\"Clean text\"]@{ shape: task }
    tag[\"Tag topics\"]@{ shape: task }
    clean --> tag
  end
  processing@{ view: \"collapsed\" }
  flow output[\"Output\"]
    publish[\"Publish\"]@{ shape: action }
  end
  global
    style[\"Style guide\"]@{ shape: refdoc }
  end
  files --> clean
  tag --> publish
  publish -.- style
";
