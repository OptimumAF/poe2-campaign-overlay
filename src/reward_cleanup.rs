use std::{collections::BTreeMap, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    campaign_edition::paired_file,
    reward_catalog::{Groups, Reward},
    storage,
};

pub const BENEFITS: &[&str] = &[
    "All benefits",
    "Spirit",
    "Resistance",
    "Passive points",
    "Life or mana",
    "Other bonuses",
];

pub struct Directions {
    pub trip: &'static str,
    pub area: &'static str,
    pub waypoint: &'static str,
    pub alternative: &'static str,
    pub claim: &'static str,
}

pub fn directions(id: &str) -> Option<Directions> {
    let reward = crate::reward_catalog::by_id(id)?;
    let (trip, waypoint, alternative, claim) = match id {
        "beira" => (
            "Clearfell",
            "Clearfell",
            "From Clearfell Encampment, leave through the Clearfell exit.",
            "Find Beira of the Rotten Pack. Defeat her and use the Head of the Winter Wolf.",
        ),
        "crowbell" => (
            "Hunting Grounds and Freythorn",
            "Hunting Grounds",
            "Enter from the Cemetery of the Eternals if that waypoint is available.",
            "Follow the Crowbell past the giant bell to the Hunt Stone. Defeat it and use the Book of Specialisation.",
        ),
        "gembloom" => (
            "Hunting Grounds and Freythorn",
            "Freythorn",
            "From the Hunting Grounds waypoint, take the Freythorn exit.",
            "Clear the ritual altars, then activate the final altar in the circular arena. Defeat the King in the Mists and use the Gembloom Skull.",
        ),
        "una-lute" => (
            "Ogham Farmlands",
            "Ogham Farmlands",
            "Enter from the Hunting Grounds waypoint.",
            "Find Una’s Lute at her hut. Take it to Una in Clearfell Encampment, then use the Book of Specialisation.",
        ),
        "candlemass" => (
            "Ogham Manor",
            "Ogham Manor",
            "Enter through the Manor Ramparts from its waypoint.",
            "Defeat Candlemass, the Living Rite, and use his essence.",
        ),
        "kabala" => (
            "Keth",
            "Keth",
            "Use the Desert Map at the Ardura Caravan to select Keth.",
            "Find and defeat Kabala, the Constrictor Queen. Use the Book of Specialisation.",
        ),
        "ancient-vows" => (
            "Valley of the Titans",
            "Valley of the Titans",
            "Use the Desert Map at the Ardura Caravan to select the valley.",
            "Bring the Kabala Clan Relic from Keth and the Sun Clan Relic from the Bone Pits to the Relic Altar. Insert both and select a charm bonus.",
        ),
        "final-letter" => (
            "Deshar and the Spires",
            "Deshar",
            "Backtrack into Deshar from the Path of Mourning waypoint.",
            "Find the Fallen Dekhara and take the Final Letter to Shambrin at the Ardura Caravan. Use the Book of Specialisation he gives you.",
        ),
        "garukhan" => (
            "Deshar and the Spires",
            "The Spires of Deshar",
            "Enter from the Path of Mourning if you can reach its waypoint.",
            "Interact with the Sisters of Garukhan monument to grant the lightning resistance.",
        ),
        "silverfist" => (
            "Jungle Ruins and Venom Crypts",
            "Jungle Ruins",
            "Enter from the Infested Barrens waypoint.",
            "Find the ruined pillars at Mighty Silverfist’s arena, defeat him, and use the Book of Specialisation.",
        ),
        "venom-draught" => (
            "Jungle Ruins and Venom Crypts",
            "The Venom Crypts",
            "Use the Jungle Ruins waypoint and find the Venom Crypts exit.",
            "Find the Corpse-Snake Venom in the crypts and bring it to Servi in the Ziggurat Encampment. Choose and use a draught.",
        ),
        "blackjaw" => (
            "Jiquani’s Machinarium",
            "Jiquani’s Machinarium",
            "Take the Machinarium exit from Chimeral Wetlands if you can reach its waypoint.",
            "Use a Small Soul Core to open the Oubliette. Defeat Blackjaw and use the Flame Core.",
        ),
        "gemrot" => (
            "Azak Bog",
            "The Azak Bog",
            "Enter the bog from the Matlan Waterways after opening the route.",
            "Find Ignagduk in the bog. Defeat her and use the Gemrot Skull.",
        ),
        "sacrificial-heart" => (
            "Aggorat",
            "Aggorat",
            "From the Utzaal waypoint, follow its exit into Aggorat.",
            "Bring the Sacrificial Heart from Utzaal or Aggorat to the Sacrificial Dais. Place it and use the dagger to receive the points.",
        ),
        "mist-tome" => (
            "Journey’s End",
            "Journey’s End",
            "Sail from Kingsmarch to Kedge Bay, then continue into Journey’s End.",
            "Complete Dark Mists by obtaining the spikes, freeing Freya and defeating Omniphobia. Return to Tujen in Kingsmarch and use the Mist-shrouded Tome.",
        ),
        "navali-rest" => (
            "Eye of Hinekora and Halls of the Dead",
            "Eye of Hinekora",
            "In Kingsmarch, use Makoru’s island travel after unlocking the island.",
            "Find Navali’s resting place in the Silent Hall after the tests and pay respects.",
        ),
        "tawhoa" | "tasalio" | "ngamahu" => {
            let claim = match id {
                "tawhoa" => {
                    "Complete Tawhoa’s Test. Trade its blank tattoo at the nearby totem, then use the tattoo you chose."
                }
                "tasalio" => {
                    "Complete Tasalio’s Test. Trade its blank tattoo at the nearby totem, then use the tattoo you chose."
                }
                _ => {
                    "Complete Ngamahu’s Test. Trade its blank tattoo at the nearby totem, then use the tattoo you chose."
                }
            };
            (
                "Eye of Hinekora and Halls of the Dead",
                "Halls of the Dead",
                "Continue through the Eye of Hinekora to the Halls of the Dead.",
                claim,
            )
        }
        "hinekora-tattoo" => (
            "Eye of Hinekora and Halls of the Dead",
            "Halls of the Dead",
            "Continue from the Eye of Hinekora waypoint.",
            "Defeat Yama for the Silver Coin. Take the portal to the Trial of the Ancestors, speak to Navali and Hinekora, and use the Tattoo of Hinekora.",
        ),
        "justice" => (
            "Abandoned Prison",
            "Abandoned Prison",
            "Use Makoru’s island travel in Kingsmarch.",
            "Find the Chapel Key and open the chapel. Clear it and select a recovery bonus at the Goddess of Justice.",
        ),
        "warden-ledger" => (
            "Wolvenhold",
            "Wolvenhold",
            "Enter from Holten after reaching its waypoint.",
            "Defeat Oswin, the Dread Warden, and use the Warden’s Ledger to claim the points.",
        ),
        "khari-bosses" => (
            "Khari Crossing",
            "The Khari Bazaar",
            "Take the Khari Crossing exit from the bazaar. The crossing has no waypoint.",
            "Defeat both Akthi and Anundr. Return to Risu at the Khari Bazaar, then use the Book of Specialisation.",
        ),
        "molten-gift" => (
            "Khari Crossing",
            "The Khari Bazaar",
            "Take the Khari Crossing exit from the bazaar. The crossing has no waypoint.",
            "Find the Molten Shrine and enter Skullmaw Stairway. Pick up and use Molten One’s Gift.",
        ),
        "seven-pillars" => (
            "Qimah",
            "Qimah",
            "Use the Galai Gates waypoint and continue to Qimah.",
            "Find the seven pillars in Qimah. Choose a boon, then record which benefit you received.",
        ),
        "cave-yeti" => (
            "Mount Kriar",
            "Howling Caves",
            "From the Glacial Tarn waypoint, continue into Howling Caves.",
            "Defeat the Abominable Yeti and take the Icy Tusks to Hilda at the Glade. Use the Book of Specialisation.",
        ),
        "gemcrust" => (
            "Mount Kriar",
            "Kriar Village",
            "From the Glade, cross the Ashen Forest into Kriar Village.",
            "Defeat Lythara, the Wayward Spear, and use the Gemcrust Skull.",
        ),
        "siege-oriath" => (
            "Kingsmarch",
            "Kingsmarch",
            "Return to Kingsmarch from an unlocked town waypoint.",
            "Finish the three Interludes. Speak to the Hooded One in Kingsmarch, then use the Book of Specialisation he gives you.",
        ),
        "cisterns-vial" => (
            "The Cisterns",
            "The Cisterns",
            "Enter from the Slums of Theopolis.",
            "Destroy the roach nests, return to the Hideaway and use the quest vial. Use the map to check the permanent bonus.",
        ),
        "arena-book" => (
            "The Grand Arena",
            "The Grand Arena",
            "Return to the Plaza of Patrons and take the arena exit.",
            "Recover Veronica after the arena fight. Return to the Hideaway for the book and use it.",
        ),
        "crypt-spirit" => (
            "Blighted Crypt",
            "Blighted Crypt",
            "Enter the crypt from the Hallowed Tombs.",
            "Defeat the source of the blight and use the skull to gain Spirit.",
        ),
        "den-book" => (
            "Den of Pleasure",
            "Den of Pleasure",
            "Enter from the Fallen Estates or the Undercroft.",
            "Defeat Armando and use the Book of Specialisation.",
        ),
        "oriana-book" => (
            "Oriana's Dream",
            "Oriana's Dream",
            "Use the portal in the Corrupted Expanse after the first three dreams.",
            "Defeat Oriana at the church and use the book before leaving the dream.",
        ),
        "refuge-book" => (
            "The Ziggurat Refuge",
            "The Ziggurat Refuge",
            "Complete the Nexus of Nightmare to reach the refuge.",
            "After defeating the Beast, finish the quest with Doryani. Check your passives before marking this reward.",
        ),
        _ => return None,
    };
    Some(Directions {
        trip,
        area: reward
            .source
            .split_once(" • ")
            .map_or(reward.source, |(area, _)| area),
        waypoint,
        alternative,
        claim,
    })
}

pub fn at_stop(id: &str, zone: &str, title: Option<&str>, route: &Directions) -> bool {
    let extra_areas: &[&str] = match id {
        "una-lute" => &["G1_town"],
        "final-letter" => &["G2_town"],
        "venom-draught" => &["G3_town"],
        "mist-tome" => &["G4_town"],
        "hinekora-tattoo" => &["G4_4_2", "G4_4_3"],
        "warden-ledger" => &["P1_5"],
        "khari-bosses" | "molten-gift" => &["P2_1", "P2_town"],
        "seven-pillars" => &["P2_6"],
        "gemcrust" => &["P3_2"],
        "cave-yeti" => &["P3_4", "P3_town"],
        "cisterns-vial" | "arena-book" => &["G5_town"],
        "refuge-book" => &["G6_6_2", "G_Endgame_Town"],
        _ => &[],
    };
    let comparable = |name: &str| name.trim_start_matches("The ").replace('’', "'");
    extra_areas
        .iter()
        .any(|area| area.eq_ignore_ascii_case(zone))
        || title.is_some_and(|title| {
            [route.area, route.waypoint]
                .into_iter()
                .any(|area| comparable(title) == comparable(area))
        })
}

fn matches_benefit(reward: &Reward, benefit: usize) -> bool {
    let names =
        std::iter::once(reward.effect).chain(reward.choices.iter().map(|choice| choice.title));
    match benefit {
        0 => true,
        1 => names.into_iter().any(|name| name.contains("Spirit")),
        2 => names.into_iter().any(|name| name.contains("resistance")),
        3 => names
            .into_iter()
            .any(|name| name.contains("passive points")),
        4 => names
            .into_iter()
            .any(|name| name.contains("life") || name.contains("mana")),
        _ => (1..5).all(|kind| !matches_benefit(reward, kind)),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub name: &'static str,
    pub stops: Vec<&'static str>,
}

pub fn matching(
    groups: Groups,
    act: Option<usize>,
    benefit: usize,
) -> impl Iterator<Item = &'static Reward> {
    groups
        .iter()
        .enumerate()
        .filter(move |(index, _)| act.is_none_or(|act| act == *index))
        .flat_map(|(_, (_, rewards))| rewards.iter())
        .filter(move |reward| matches_benefit(reward, benefit))
}

pub fn candidates(
    groups: Groups,
    act: Option<usize>,
    benefit: usize,
    mut confirmed: impl FnMut(&str) -> bool,
) -> Vec<Candidate> {
    let mut trips: Vec<Candidate> = Vec::new();
    for reward in matching(groups, act, benefit) {
        if confirmed(reward.id) || !matches_benefit(reward, benefit) {
            continue;
        }
        let title = directions(reward.id).map_or(reward.source, |route| route.trip);
        if let Some(trip) = trips.iter_mut().find(|trip| trip.name == title) {
            trip.stops.push(reward.id);
        } else {
            trips.push(Candidate {
                name: title,
                stops: vec![reward.id],
            });
        }
    }
    trips
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Trip {
    pub name: String,
    pub stops: Vec<String>,
    pub deferred: bool,
    pub via_alternative: bool,
}

impl Trip {
    pub fn from_candidate(candidate: &Candidate, via_alternative: bool) -> Self {
        Self {
            name: candidate.name.to_owned(),
            stops: candidate.stops.iter().map(ToString::to_string).collect(),
            deferred: false,
            via_alternative,
        }
    }

    pub fn pending<'a>(
        &'a self,
        mut claimed: impl FnMut(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, &'static Reward)> + 'a {
        self.stops
            .iter()
            .enumerate()
            .filter_map(move |(index, id)| {
                let reward = crate::reward_catalog::by_id(id)?;
                (!claimed(id)).then_some((index, reward))
            })
    }
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Plans(BTreeMap<String, Trip>);

impl Plans {
    pub fn get(&self, character: &str) -> Option<&Trip> {
        self.0.get(&character.to_lowercase())
    }

    pub fn set(&mut self, character: &str, trip: Option<Trip>) {
        let key = character.to_lowercase();
        if let Some(trip) = trip {
            self.0.insert(key, trip);
        } else {
            self.0.remove(&key);
        }
    }

    pub fn load(profile: &Path) -> io::Result<Self> {
        Ok(storage::read(&paired_file(profile, "reward-cleanup"))?.unwrap_or_default())
    }

    pub fn save(&self, profile: &Path) -> io::Result<()> {
        storage::write(&paired_file(profile, "reward-cleanup"), self)
    }
}
