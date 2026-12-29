pub const VERSION: u32 = 1;
pub const BEIRA_EFFECT: &str = "+10% to [Resistances|Cold Resistance].";
const LIGHTNING: &str = "+10% to [Resistances|Lightning Resistance].";
const SPIRIT: &str = "+30 to [Spirit|Spirit].";
const BOOK: &str = "2 Weapon Set Passive Skill Points.";

pub struct Reward {
    pub id: &'static str,
    pub source: &'static str,
    pub effect: &'static str,
    pub areas: &'static [&'static str],
    pub effects: &'static [&'static str],
    pub choices: &'static [Choice],
    pub legacy_objective: Option<&'static str>,
}

pub struct Choice {
    pub id: &'static str,
    pub title: &'static str,
    pub receipt: &'static str,
}

const fn choice(id: &'static str, title: &'static str, receipt: &'static str) -> Choice {
    Choice { id, title, receipt }
}

const fn reward(id: &'static str, source: &'static str, effect: &'static str) -> Reward {
    Reward {
        id,
        source,
        effect,
        areas: &[],
        effects: &[],
        choices: &[],
        legacy_objective: None,
    }
}

impl Reward {
    const fn log(
        mut self,
        areas: &'static [&'static str],
        effects: &'static [&'static str],
    ) -> Self {
        self.areas = areas;
        self.effects = effects;
        self
    }

    const fn with_choices(
        mut self,
        areas: &'static [&'static str],
        choices: &'static [Choice],
    ) -> Self {
        self.areas = areas;
        self.choices = choices;
        self
    }

    const fn legacy(mut self, objective: &'static str) -> Self {
        self.legacy_objective = Some(objective);
        self
    }

    pub fn receipts(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.effects
            .iter()
            .copied()
            .chain(self.choices.iter().map(|choice| choice.receipt))
    }
}

pub fn all() -> impl Iterator<Item = &'static Reward> {
    GROUPS
        .iter()
        .chain(&FULL_RELEASE[4..])
        .flat_map(|(_, group)| group.iter())
}

pub fn by_id(id: &str) -> Option<&'static Reward> {
    all().find(|reward| reward.id == id)
}

pub type Groups = &'static [(&'static str, &'static [Reward])];

pub fn groups(full_release: bool) -> Groups {
    if full_release { FULL_RELEASE } else { GROUPS }
}

pub const GROUPS: Groups = &[
    (
        "Act 1",
        &[
            reward("beira", "Clearfell • Beira", "+10% cold resistance")
                .log(&[], &[BEIRA_EFFECT])
                .legacy("beira-cold-resistance"),
            reward(
                "crowbell",
                "Hunting Grounds • Crowbell",
                "2 weapon set passive points",
            )
            .log(&["G1_11"], &[BOOK])
            .legacy("hunting-grounds-optional-reward"),
            reward(
                "gembloom",
                "Freythorn • King in the Mists",
                "+30 Spirit from the Gembloom Skull",
            )
            .log(&["G1_12"], &[SPIRIT])
            .legacy("freythorn-optional-reward"),
            reward(
                "una-lute",
                "Ogham Farmlands • Una's Lute",
                "2 weapon set passive points",
            ),
            reward("candlemass", "Ogham Manor • Candlemass", "+20 maximum life")
                .log(&[], &["+20 to maximum Life."])
                .legacy("ogham-manor-optional-reward"),
        ],
    ),
    (
        "Act 2",
        &[
            reward("kabala", "Keth • Kabala", "2 weapon set passive points")
                .log(&["G2_4_1"], &[BOOK]),
            reward(
                "ancient-vows",
                "Valley of the Titans • Relic Altar",
                "+1 charm slot and a choice of charm bonus",
            )
            .log(&["G2_6"], &["+1 [Charm] Slot."])
            .with_choices(
                &["G2_6"],
                &[
                    choice(
                        "charges",
                        "30% increased charm charges gained",
                        "30% increased [Charm] Charges gained.",
                    ),
                    choice(
                        "duration",
                        "30% increased charm effect duration",
                        "30% increased [Charm] Effect Duration.",
                    ),
                ],
            ),
            reward(
                "final-letter",
                "Deshar • Fallen Dekhara's letter",
                "2 weapon set passive points from Shambrin",
            ),
            reward(
                "garukhan",
                "Spires of Deshar • Sisters of Garukhan",
                "+10% lightning resistance",
            )
            .log(&["G2_9_2"], &[LIGHTNING])
            .legacy("spires-of-deshar-optional-reward"),
        ],
    ),
    (
        "Act 3",
        &[
            reward(
                "silverfist",
                "Jungle Ruins • Mighty Silverfist",
                "2 weapon set passive points",
            )
            .log(&["G3_3"], &[BOOK]),
            reward(
                "venom-draught",
                "Venom Crypts • Corpse-Snake Venom",
                "Choose a permanent draught from Servi",
            )
            .with_choices(
                &[],
                &[
                    choice(
                        "stun",
                        "25% increased stun threshold",
                        "25% increased [StunThreshold|Stun Threshold].",
                    ),
                    choice(
                        "ailments",
                        "30% increased elemental ailment threshold",
                        "30% increased [AilmentThreshold|Elemental Ailment Threshold].",
                    ),
                    choice(
                        "mana",
                        "25% increased mana regeneration rate",
                        "25% increased Mana Regeneration Rate.",
                    ),
                ],
            ),
            reward(
                "blackjaw",
                "Jiquani's Machinarium • Blackjaw",
                "+10% fire resistance from the Flame Core",
            )
            .log(&[], &["+10% to [Resistances|Fire Resistance]."])
            .legacy("jiquanis-machinarium-optional-reward"),
            reward(
                "gemrot",
                "Azak Bog • Ignagduk",
                "+30 Spirit from the Gemrot Skull",
            )
            .log(&["G3_7"], &[SPIRIT])
            .legacy("ignagduks-spirit"),
            reward(
                "sacrificial-heart",
                "Aggorat • Sacrificial Heart",
                "2 weapon set passive points at the Dais",
            )
            .log(&["G3_16"], &[BOOK]),
        ],
    ),
    (
        "Act 4",
        &[
            reward(
                "sulphite",
                "Isle of Kin • The Blind Beast quest",
                "+10% lightning resistance from the Sulphite Potion",
            )
            .log(&["G4_1_1"], &[LIGHTNING]),
            reward(
                "mist-tome",
                "Journey's End • Omniphobia / Dark Mists",
                "2 weapon set passive points from the Mist-shrouded Tome",
            )
            .log(&["G4_2_2"], &[BOOK]),
            reward(
                "navali-rest",
                "Eye of Hinekora • Silent Hall",
                "5% increased maximum mana",
            )
            .log(&["G4_4_1"], &["5% increased maximum Mana."])
            .legacy("pay-respects"),
            reward(
                "tawhoa",
                "Halls of the Dead • Tawhoa's Test",
                "Tattoo choice of Dexterity or lightning resistance",
            )
            .with_choices(
                &["G4_4_2"],
                &[
                    choice("dexterity", "+5 Dexterity", "+5 to [Dexterity|Dexterity]."),
                    choice(
                        "lightning",
                        "+5% lightning resistance",
                        "+5% to [Resistances|Lightning Resistance].",
                    ),
                ],
            ),
            reward(
                "tasalio",
                "Halls of the Dead • Tasalio's Test",
                "Tattoo choice of Intelligence or cold resistance",
            )
            .with_choices(
                &["G4_4_2"],
                &[
                    choice(
                        "intelligence",
                        "+5 Intelligence",
                        "+5 to [Intelligence|Intelligence].",
                    ),
                    choice(
                        "cold",
                        "+5% cold resistance",
                        "+5% to [Resistances|Cold Resistance].",
                    ),
                ],
            ),
            reward(
                "ngamahu",
                "Halls of the Dead • Ngamahu's Test",
                "Tattoo choice of Strength or fire resistance",
            )
            .with_choices(
                &["G4_4_2"],
                &[
                    choice("strength", "+5 Strength", "+5 to [Strength|Strength]."),
                    choice(
                        "fire",
                        "+5% fire resistance",
                        "+5% to [Resistances|Fire Resistance].",
                    ),
                ],
            ),
            reward(
                "hinekora-tattoo",
                "Trial of the Ancestors • Yama and Navali",
                "2 weapon set passive points from Navali after Yama",
            )
            .log(&["G4_4_3"], &[BOOK])
            .legacy("tattoo-of-hinekora"),
            reward(
                "justice",
                "Abandoned Prison • Goddess of Justice",
                "Choose increased life or mana recovery from flasks",
            )
            .with_choices(
                &[],
                &[
                    choice(
                        "life",
                        "30% increased life recovery from flasks",
                        "30% increased Life Recovery from [Flask|Flasks].",
                    ),
                    choice(
                        "mana",
                        "30% increased mana recovery from flasks",
                        "30% increased Mana Recovery from [Flask|Flasks].",
                    ),
                ],
            )
            .legacy("goddess-of-justice-flask"),
        ],
    ),
    (
        "Early Access Interludes",
        &[
            reward(
                "warden-ledger",
                "Wolvenhold • Oswin",
                "2 weapon set passive points from the Warden's Ledger",
            )
            .log(&["P1_5"], &[BOOK]),
            reward(
                "khari-bosses",
                "Khari Crossing • Akthi and Anundr",
                "2 weapon set passive points",
            ),
            reward(
                "molten-gift",
                "Khari Crossing • Molten Shrine",
                "5% increased maximum life",
            )
            .log(&["P2_1", "P2_town"], &["5% increased maximum Life."]),
            reward(
                "seven-pillars",
                "Qimah • The Seven Pillars",
                "Choose a bonus at one of the pillars",
            )
            .with_choices(
                &["P2_6"],
                &[
                    choice(
                        "attributes",
                        "+5 to all attributes",
                        "+5 to all [Attributes|Attributes].",
                    ),
                    choice(
                        "defences",
                        "15% increased global defences",
                        "15% increased Global Defences.",
                    ),
                    choice(
                        "presence",
                        "20% increased presence area of effect",
                        "20% increased Presence Area of Effect.",
                    ),
                    choice(
                        "cooldown",
                        "12% increased cooldown recovery rate",
                        "12% increased Cooldown Recovery Rate.",
                    ),
                    choice(
                        "movement",
                        "3% increased movement speed",
                        "3% increased Movement Speed.",
                    ),
                    choice(
                        "resistance",
                        "+5% to all elemental resistances",
                        "+5% to all Elemental Resistances.",
                    ),
                    choice(
                        "experience",
                        "5% increased experience gain",
                        "5% increased Experience Gain.",
                    ),
                ],
            ),
            reward(
                "cave-yeti",
                "Howling Caves • Abominable Yeti",
                "2 weapon set passive points",
            ),
            reward(
                "gemcrust",
                "Kriar Village • Lythara",
                "+40 Spirit from the Gemcrust Skull",
            )
            .log(&["P3_2", "P3_town"], &["+40 to [Spirit|Spirit]."]),
            reward(
                "siege-oriath",
                "Kingsmarch • Siege of Oriath",
                "2 weapon set passive points from the interlude finale",
            ),
        ],
    ),
];

const FULL_RELEASE: Groups = &[
    GROUPS[0],
    GROUPS[1],
    GROUPS[2],
    GROUPS[3],
    (
        "Act 5",
        &[
            reward(
                "cisterns-vial",
                "The Cisterns • Waterwheel",
                "5% increased maximum life from the vial",
            ),
            reward(
                "arena-book",
                "The Grand Arena • Dear Veronica",
                "2 weapon set passive points",
            ),
            reward(
                "crypt-spirit",
                "Blighted Crypt • Heart of the Blight",
                "+40 Spirit from the skull",
            ),
            reward(
                "den-book",
                "Den of Pleasure • Armando",
                "2 weapon set passive points",
            ),
        ],
    ),
    (
        "Act 6",
        &[
            reward(
                "oriana-book",
                "Oriana's Dream • Oriana",
                "2 weapon set passive points",
            ),
            reward(
                "refuge-book",
                "The Ziggurat Refuge • The Beast",
                "2 weapon set passive points from the final quest",
            ),
        ],
    ),
];
