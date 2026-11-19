//! One example of every diagram type (mermaid slice tests and review
//! shots), each with the labels a reader should find drawn.

/// (name, source, labels that must be drawn).
pub(crate) const ALL: [(&str, &str, &[&str]); 15] = [
    (
        "flowchart",
        FLOW,
        &["Start", "Is it ready?", "Ship it", "Retry later"],
    ),
    (
        "sequence",
        SEQUENCE,
        &["Alice", "Bob", "Hello Bob", "Every minute"],
    ),
    (
        "class",
        CLASS,
        &["Animal", "Duck", "+swim()", "«interface»"],
    ),
    ("state", STATE, &["Still", "Moving", "Crash", "Working"]),
    ("er", ER, &["CUSTOMER", "ORDER", "places", "custNumber"]),
    ("gantt", GANTT, &["Design", "Build", "Release", "Planning"]),
    ("pie", PIE, &["Dogs", "Cats", "Pets adopted"]),
    (
        "journey",
        JOURNEY,
        &["Make tea", "Go upstairs", "Me", "Go to work"],
    ),
    (
        "timeline",
        TIMELINE,
        &["2002", "LinkedIn", "Facebook", "Social media"],
    ),
    (
        "mindmap",
        MINDMAP,
        &["Mind maps", "Origins", "Research", "Tools"],
    ),
    ("gitgraph", GIT, &["main", "develop", "v1.0"]),
    (
        "quadrant",
        QUADRANT,
        &["Campaign A", "We should expand", "Low Reach"],
    ),
    ("xychart", XY, &["Sales revenue", "jan", "dec"]),
    (
        "requirement",
        REQUIREMENT,
        &["test_req", "test_entity", "«satisfies»"],
    ),
    ("sankey", SANKEY, &["Bio-conversion", "Liquid"]),
];

pub(crate) const FLOW: &str = "%% A small release flow
flowchart TD
    A[Start] --> B{Is it ready?}
    B -->|yes| C([Ship it])
    B -->|no| D[Retry later]
    D --> B
    C --> E[(Archive)]
    subgraph checks [Checks]
        direction LR
        F[[Lint]] --> G>Tests]
    end
    A --> F
    G --> B
    classDef warm fill:#fde8c8,stroke:#d08020,color:#3a2400
    class D warm
    style C fill:#d8f0e0,stroke:#2e8b57
    click A \"https://example.org\" \"never followed\"
";

pub(crate) const SEQUENCE: &str = "sequenceDiagram
    autonumber
    participant A as Alice
    actor B as Bob
    participant C as Carol
    A->>+B: Hello Bob
    loop Every minute
        B-->>A: Still here
    end
    alt is sick
        B->>C: Not so good
    else is well
        B->>C: Feeling fresh
    end
    Note right of C: Carol thinks
    opt Extra
        C-)A: Async ping
    end
    par Alice to Bob
        A->>B: Hi
    and Alice to Carol
        A->>C: Hi
    end
    critical Connect
        A->>C: Open
    option Timeout
        A-xC: Give up
    end
    B-->>-A: Bye
";

pub(crate) const CLASS: &str = "classDiagram
    direction TB
    class Animal {
        <<interface>>
        +String name
        +int age
        +makeSound()* void
        +count()$ int
    }
    class Duck {
        +String beakColor
        +swim()
        +quack()
    }
    class Fish {
        -int sizeInFeet
        -canEat()
    }
    class Zebra {
        +bool is_wild
        +run()
    }
    Animal <|-- Duck
    Animal <|-- Fish
    Animal <|-- Zebra
    Duck \"1\" *-- \"many\" Egg : lays
    Fish o-- Fin
    Zebra ..> Grass : eats
    namespace Pond {
        class Egg
        class Fin
    }
    note for Duck \"can fly\\nand swim\"
";

pub(crate) const STATE: &str = "stateDiagram-v2
    [*] --> Still
    Still --> [*]
    Still --> Moving : push
    Moving --> Still : stop
    Moving --> Crash
    Crash --> [*]
    state Working {
        [*] --> Idle
        Idle --> Busy : job
        Busy --> Idle
        --
        [*] --> Listening
    }
    Still --> Working
    state check <<choice>>
    Working --> check
    check --> Still : ok
    check --> Crash : broken
    note right of Crash : Call support
";

pub(crate) const ER: &str = "erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE-ITEM : contains
    CUSTOMER }|..|{ DELIVERY-ADDRESS : uses
    CUSTOMER {
        string name
        string custNumber PK \"unique\"
        string email UK
    }
    ORDER {
        int orderNumber PK
        string deliveryAddress FK
    }
";

pub(crate) const GANTT: &str = "gantt
    title Planning
    dateFormat YYYY-MM-DD
    axisFormat %b %d
    excludes weekends
    section Design
    Research         :done, a1, 2024-01-01, 5d
    Design           :active, a2, after a1, 1w
    section Build
    Build            :crit, b1, after a2, 10d
    Review           :b2, after b1, 2d
    Release          :milestone, m1, after b2, 0d
";

pub(crate) const PIE: &str = "pie showData
    title Pets adopted
    \"Dogs\" : 386
    \"Cats\" : 85.5
    \"Rats\" : 15
";

pub(crate) const JOURNEY: &str = "journey
    title My working day
    section Go to work
        Make tea: 5: Me
        Go upstairs: 3: Me
        Do work: 1: Me, Cat
    section Go home
        Go downstairs: 5: Me
        Sit down: 4: Me
";

pub(crate) const TIMELINE: &str = "timeline
    title Social media
    section Early
        2002 : LinkedIn
        2004 : Facebook : Google
    section Later
        2005 : YouTube
        2006 : Twitter
             : Spotify
";

pub(crate) const MINDMAP: &str = "mindmap
  root((Mind maps))
    Origins
      Long history
      ::icon(fa fa-book)
      Popularisation
    Research
      On effectiveness
      [On features]
    Tools
      (Pen and paper)
      {{Mermaid}}
      ))Bang((
";

pub(crate) const GIT: &str = "gitGraph
    commit id: \"init\"
    commit
    branch develop
    checkout develop
    commit
    commit id: \"feature\" type: HIGHLIGHT
    checkout main
    merge develop tag: \"v1.0\"
    commit type: REVERSE
    branch hotfix
    commit
    checkout main
    cherry-pick id: \"feature\"
";

pub(crate) const QUADRANT: &str = "quadrantChart
    title Reach and engagement
    x-axis Low Reach --> High Reach
    y-axis Low Engagement --> High Engagement
    quadrant-1 We should expand
    quadrant-2 Need to promote
    quadrant-3 Re-evaluate
    quadrant-4 May be improved
    Campaign A: [0.3, 0.6]
    Campaign B: [0.45, 0.23]
    Campaign C: [0.57, 0.69]
    Campaign D: [0.78, 0.34]
";

pub(crate) const XY: &str = "xychart-beta
    title \"Sales revenue\"
    x-axis [jan, feb, mar, apr, may, jun, jul, aug, sep, oct, nov, dec]
    y-axis \"Revenue (k$)\" 4000 --> 11000
    bar [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
    line [5000, 6000, 7500, 8200, 9500, 10500, 11000, 10200, 9200, 8500, 7000, 6000]
";

pub(crate) const REQUIREMENT: &str = "requirementDiagram
    requirement test_req {
        id: 1
        text: the test text.
        risk: high
        verifymethod: test
    }
    functionalRequirement test_req2 {
        id: 1.1
        text: the second test text.
        risk: low
        verifymethod: inspection
    }
    element test_entity {
        type: simulation
    }
    test_entity - satisfies -> test_req2
    test_req - contains -> test_req2
";

pub(crate) const SANKEY: &str = "sankey-beta
    Agricultural waste,Bio-conversion,124.7
    Bio-conversion,Liquid,0.6
    Bio-conversion,Losses,26.9
    Bio-conversion,Solid,280.3
    Bio-conversion,Gas,81.1
    \"Biofuel imports\",Liquid,35
    Coal imports,Coal,11.6
    Coal,Solid,75.6
";
