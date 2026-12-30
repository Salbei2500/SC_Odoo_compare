//! Alle inhaltlichen Einstellungen: was zaehlt als Item, wohin gehoert es, welche Schreibweisen sind gleich.
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// Item-Typen, die in die Liste gehoeren. Alles andere (Tueren, Sitze, Triebwerke ...) wird ignoriert.
const TYPEN: &str = "Paints WeaponPersonal WeaponAttachment WeaponGun NOITEM_Vehicle FlightController PowerPlant Cooler
Shield QuantumDrive JumpDrive Radar LifeSupportGenerator EMP QuantumInterdictionGenerator MissileLauncher
GroundVehicleMissileLauncher BombLauncher Missile Bomb Turret Module MiningModifier WeaponMining SalvageHead
SalvageModifier TractorBeam TowingBeam ExternalFuelTank DockingCollar Food Drink FPS_Consumable RemovableChip MobiGlas
Gadget Misc Cargo Container InventoryContainer Flair_Surface Flair_Wall Flair_Floor Flair_Cockpit Crafter Usable Battery
Grenade Char_Clothing_Backpack Currency";
const TYP_PRAEFIX: [&str; 3] = ["Char_Armor_", "Char_Clothing_", "Char_Accessory_"];

pub fn ist_tragbar(typ: &str) -> bool {
    TYP_PRAEFIX.iter().any(|p| typ.starts_with(p))
}
pub fn typ_erlaubt(typ: &str) -> bool {
    static T: LazyLock<HashSet<&str>> = LazyLock::new(|| TYPEN.split_whitespace().collect());
    T.contains(typ) || ist_tragbar(typ)
}

/// Typen mit fester Kategorie. Radar bis Grenade gibt es in der Liste bisher nicht.
pub fn feste_kategorie(typ: &str) -> Option<&'static str> {
    Some(match typ {
        "Radar" => "Ship Components / Radar",
        "LifeSupportGenerator" => "Ship Components / Life Support",
        "EMP" => "Ship Weapons / EMP",
        "QuantumInterdictionGenerator" => "Ship Weapons / Quantum Interdiction",
        "Crafter" => "Other / Crafting",
        "Grenade" => "Weapons / Grenade",
        "Paints" => "Ships / Skin",
        "FlightController" => "Ship Components / Flight Blade",
        "SalvageModifier" => "Salvage / Module",
        "ExternalFuelTank" | "DockingCollar" => "Refueling / Module",
        "MobiGlas" => "Gadgets / MobiGlas",
        "GroundVehicleMissileLauncher" | "BombLauncher" => "Ship Weapons / Missile Rack",
        "Missile" => "Ship Weapons / Missiles & Torpedos",
        "Food" | "Drink" => "Consumables / Food",
        "Module" => "Ships / Module",
        "Char_Clothing_Backpack" => "Clothing / Clothing",
        "InventoryContainer" => "Other / Container",
        "Battery" => "Other / Collectibles",
        "RemovableChip" => "Gadgets / Keycards",
        _ => return None,
    })
}
/// Kategorie nach der Zeile "Item Type:" in der Beschreibung
pub fn text_kategorie(itemtyp: &str) -> Option<&'static str> {
    match itemtyp {
        "HMG" => Some("Weapons / HMG"),
        "Grenade" => Some("Weapons / Grenade"),
        _ => None,
    }
}
/// Schiffsrolle im Spiel -> Unterkategorie von "Ships"
pub fn rolle(r: &str) -> &str {
    match r {
        "Anti-Air" => "Anti-Aircraft",
        "Light Mining" | "Medium Mining" | "Heavy Mining" => "Mining",
        "Racing" => "Racer",
        "Luxury Touring" => "Touring",
        "Passenger" => "Transport",
        "Interceptor" => "Interdiction",
        "Heavy Bomber" | "Heavy Fighter / Bomber" => "Bomber",
        "Heavy Tank" | "Light Tank" | "Anti-Vehicle" => "Combat",
        "Modular" | "Generalist" => "Versatile",
        "Starter / Light Freight" => "Starter-Light Freighter",
        "Starter / Pathfinder" => "Starter-Touring",
        "Starter / Light Mining" => "Starter-Mining",
        "Starter / Light Salvage" => "Light Salvage",
        "Starter / Light Fighter" => "Starter-Light Fighter",
        "Light Carrier" | "Snub Carrier" => "Vehicle Transport",
        "Medium Salvage" => "Salvage",
        "Heavy Dropship" => "Dropship",
        "Medium Freight / Gun Ship" => "Medium Freight-Gunship",
        "Fabrication" | "Cleaning" | "Recovery" => "Industrial, Civilian",
        _ => r,
    }
}
pub fn komponente(typ: &str) -> Option<&'static str> {
    Some(match typ {
        "Cooler" => "Cooler",
        "PowerPlant" => "Power Plant",
        "Shield" => "Shield",
        "QuantumDrive" => "Quantum Drive",
        "JumpDrive" => "Jump Drive",
        "Radar" => "Radar",
        "LifeSupportGenerator" => "Life Support",
        _ => return None,
    })
}

/// Interne oder namenlose Objekte, die keine echten Gegenstaende sind
const RAUS: &str = "Turret|Remote Turret|Manned Turret|Tractor Beam|Fuel Tank|Fuel Tanks|Cooling Units|Data Drive|Power Relay|Radar|\
Missile Rack|Module|Mining Modules|Tractor Beam Module|Battery|Bed|Bottle|Brush|Comb|Condiment|Confidential|Consumer Goods|Container|Cosmetics|\
Datapad|Deck Cap|Gift|Hair Care Product|Lockbox|Package|Personal Care Product|Pipe|Probe|Quantity|Rock Slab|Safe|Shipment|Small Box|Soap|\
Spray|Stash|Stolen Goods|Tube|Available|Coffee Machine|Cupboard|Door|Drink Dispenser|Evidence|Mixed Mining|Openable|Oven|Personal Storage|\
Shower|Sink|Storage|Table|Toilet|Tray|Ammo Box|Ammo Crate|Processed Goods|Small Container|Body|Docking Bay|Docking Collar|Power Suit|\
Drake Command Module|CHCO Auris PDC Monitor|RSI Bengal Carrier|Vanduul Mauler Destroyer|KRF Inmate Transport|Treat Injuries|Wall Display|Screen|\
Default JetPack|Elevator|Cooler|Heat|Life Support|Power:|Seat|Bench|Chair|Flight Recorder|Main Powerplant|Conference Table|Lamp|Coin Display Case";

pub fn name_auf_sperrliste(name: &str) -> bool {
    static R: LazyLock<HashSet<String>> = LazyLock::new(|| RAUS.split('|').map(str::to_lowercase).collect());
    R.contains(&name.to_lowercase())
}
pub fn name_intern(name: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)PLACEHOLDER|^\[?PH\b|\[BROKEN\]|^<|@|Vanduul Mauler|^Mauler |^Internal |^(AAT|AOD|FOS|MTX|PTS)-\w+ Turret|^Vanduul (Blade|Glaive|Stinger)$|Vehicle Weapon Ammun|^(Decoy|Noise) Ammunition|\(8 SCU\)|^DYL - |^Flight Blade$|^item_|_\d\d_",
        )
        .unwrap()
    });
    static TEST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\btest\b").unwrap());
    // "Metamaterial Test #146" ist echt, "... Test" sonst nicht
    R.is_match(name) || TEST.find_iter(name).any(|m| !name[m.end()..].starts_with(" #"))
}
pub fn klasse_intern(klasse: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(^|_)(test|template|debug|dummy|fake)(_|$)|^COMP_").unwrap());
    R.is_match(klasse)
}

pub const QUALITAET: [&str; 8] = [
    "Grade S+ - 999-1000Q", "Grade S - 950-998Q", "Grade A - 900-949Q", "Grade B - 800-899Q",
    "Grade C - 700-799Q", "Grade D - 600-699Q", "Grade E - 400-599Q", "Grade F - 0-399Q",
];
/// Wort im Namen, nach dem bei Ruestungen die Variante beginnt
pub fn ruestungsteil(typ: &str) -> Option<&'static str> {
    Some(match typ {
        "Char_Armor_Helmet" => "Helmet",
        "Char_Armor_Arms" => "Arms",
        "Char_Armor_Torso" => "Core",
        "Char_Armor_Legs" => "Legs",
        "Char_Armor_Backpack" => "Backpack",
        _ => return None,
    })
}
pub const KLEIDUNG: &str = "Undersuit|Flight Suit|Racing Suit|Exploration Suit|Hazard Suit|Suit|T-Shirt|Shirt|Jacket|Coat|Vest|Jumpsuit|Coveralls|Hoodie|Sweater|\
Tunic|Apron|Robe|Gown|Uniform|Poncho|Duster|Pants|Trousers|Shorts|Jeans|Skirt|Slacks|Boots|Shoes|Sandals|Slippers|Pumps|Sneakers|Loafers|Gloves|\
Hat|Cap|Beanie|Mask|Head Gear|Headgear|Bandana|Headband|Helmet|Glasses|Goggles|Eyewear|Monocle|Scarf|Sash|Harness|Top|Dress|Wraps|Backpack|Head Cover|Beret|Visor|Armor|\
Waistcoat|Waders|Panniers|Arm Bands|Balaclava|Hood|Tank|Prosthetics";

/// Woerter, die beim lockeren Vergleich nicht zaehlen
pub const FUELLWOERTER: [&str; 14] = [
    "armor", "edition", "flight", "racing", "livery", "the", "hm6", "mounted", "camo", "suit", "energy", "laser", "assault", "",
];
/// Bekannte Schreibvarianten (klein geschrieben): links wie gefunden, rechts wie verglichen. Hier ergaenzen.
pub const ALIAS: [(&str, &str); 8] = [
    ("tru barrier", "trubarrier"),
    ("marhsal", "marshal"),
    ("trudef", "truedef"),
    ("bockto", "bokto"),
    ("c.o.", "consolidated outland"),
    ("tetsudo", "testudo"),
    ("dust devil arms core", "dust devil core"),
    ("p8ar", "p8-ar"),
];
/// Vermutete Umbenennungen: Treffer landen unter "Prüfen" statt als vorhanden zu gelten.
pub const VERMUTET: [(&str, &str); 2] = [("bul-h4 ammo", "h4-pbf ammo"), ("interceptor undersuit", "interceptor")];
pub const KLASSEN: [&str; 5] = ["Civilian", "Competition", "Industrial", "Military", "Stealth"];
