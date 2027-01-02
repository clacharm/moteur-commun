//! Stocks, réservations et transferts indivisibles.
//!
//! Un travail réserve ses entrées et la place de ses sorties, puis il est
//! terminé ou annulé. Chaque opération réussit entièrement ou ne change rien.
//!
//! ```
//! use sim_resources::{Line, ResourceId, Stores};
//! let (wood, chair) = (ResourceId(1), ResourceId(2));
//! let mut stores = Stores::default();
//! let shelf = stores.add_inventory().unwrap();
//! stores.open(shelf, wood, 100, 10).unwrap();
//! stores.open(shelf, chair, 5, 0).unwrap();
//!
//! let job = stores
//!     .reserve(&[Line::new(shelf, wood, 4)], &[Line::new(shelf, chair, 1)])
//!     .unwrap();
//! assert_eq!(stores.balance(shelf, wood).unwrap().free(), 6);
//! stores.complete(job).unwrap();
//! assert_eq!(stores.balance(shelf, wood).unwrap().total, 6);
//! assert_eq!(stores.balance(shelf, chair).unwrap().total, 1);
//! ```

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Fichiers de langue des refus, à joindre à ceux de l'application.
pub const LOCALES: &[&str] = &[
    include_str!("../locales/en.toml"),
    include_str!("../locales/fr.toml"),
];

/// Ressource définie par l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ResourceId(pub u64);

/// Lieu de stockage. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InventoryId(u64);

/// Engagement en cours. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ReservationId(u64);

/// Quantité d'une ressource dans un lieu, en unités entières de cette ressource :
/// des pièces, ou des quanta de masse (`sim_units::Mass::in_quanta`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// Lieu de stockage.
    pub inventory: InventoryId,
    /// Ressource concernée.
    pub resource: ResourceId,
    /// Quantité strictement positive.
    pub amount: u64,
}

impl Line {
    /// Regroupe les trois champs.
    pub const fn new(inventory: InventoryId, resource: ResourceId, amount: u64) -> Self {
        Self {
            inventory,
            resource,
            amount,
        }
    }
}

/// État d'une ressource dans un lieu. À tout moment, `reserved <= total`
/// et `total + promised <= capacity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Balance {
    /// Quantité physiquement présente, réservations comprises.
    pub total: u64,
    /// Part déjà engagée par des travaux.
    pub reserved: u64,
    /// Entrées attendues, dont la place est gardée.
    pub promised: u64,
    /// Quantité maximale.
    pub capacity: u64,
}

impl Balance {
    /// Quantité disponible pour un nouvel engagement.
    pub fn free(&self) -> u64 {
        self.total - self.reserved
    }

    /// Place disponible pour une nouvelle entrée, sans compter la place commune du
    /// lieu : voir [`Stores::space`].
    pub fn room(&self) -> u64 {
        self.capacity - self.total - self.promised
    }
}

/// Place commune à toutes les ressources d'un lieu, dans l'unité de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    /// Place totale.
    pub capacity: u64,
    /// Place prise par les quantités présentes et par les entrées attendues.
    pub used: u64,
}

impl Space {
    /// Place encore libre.
    pub fn free(&self) -> u64 {
        self.capacity - self.used
    }
}

/// Refus. Aucun stock n'a changé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// Ce lieu n'existe pas.
    UnknownInventory(InventoryId),
    /// Ce lieu n'accepte pas cette ressource.
    NotStored(InventoryId, ResourceId),
    /// Ce lieu accepte déjà cette ressource.
    AlreadyStored(InventoryId, ResourceId),
    /// Engagement inconnu, déjà terminé ou annulé.
    UnknownReservation(ReservationId),
    /// Une quantité nulle n'a pas d'effet.
    ZeroAmount,
    /// La source et la destination sont identiques.
    SameInventory,
    /// Stock libre insuffisant.
    NotEnoughStock {
        /// Demande complète pour ce stock.
        needed: Line,
        /// Quantité libre.
        free: u64,
    },
    /// Place libre insuffisante.
    NotEnoughRoom {
        /// Demande complète pour ce stock.
        needed: Line,
        /// Place libre.
        room: u64,
    },
    /// Place commune du lieu insuffisante.
    NotEnoughSpace {
        /// Lieu concerné.
        inventory: InventoryId,
        /// Place demandée par toutes les entrées de ce lieu.
        needed: u64,
        /// Place commune encore libre.
        free: u64,
    },
    /// Quantité ou identifiant au-delà des limites du calcul.
    Overflow,
}

impl Refusal {
    /// Clé du texte à afficher à l'utilisateur, présente dans [`LOCALES`].
    pub fn key(&self) -> &'static str {
        match self {
            Self::UnknownInventory(_) => "resources.refusal.unknown_inventory",
            Self::NotStored(..) => "resources.refusal.not_stored",
            Self::AlreadyStored(..) => "resources.refusal.already_stored",
            Self::UnknownReservation(_) => "resources.refusal.unknown_reservation",
            Self::ZeroAmount => "resources.refusal.zero_amount",
            Self::SameInventory => "resources.refusal.same_inventory",
            Self::NotEnoughStock { .. } => "resources.refusal.not_enough_stock",
            Self::NotEnoughRoom { .. } => "resources.refusal.not_enough_room",
            Self::NotEnoughSpace { .. } => "resources.refusal.not_enough_space",
            Self::Overflow => "resources.refusal.overflow",
        }
    }

    /// Présente chaque ressource citée, pour la lire ou la renuméroter.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        match self {
            Self::NotStored(_, resource) | Self::AlreadyStored(_, resource) => visit(resource),
            Self::NotEnoughStock { needed, .. } | Self::NotEnoughRoom { needed, .. } => {
                visit(&mut needed.resource);
            }
            Self::UnknownInventory(_)
            | Self::UnknownReservation(_)
            | Self::ZeroAmount
            | Self::SameInventory
            | Self::NotEnoughSpace { .. }
            | Self::Overflow => {}
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({self:?})", self.key())
    }
}
impl std::error::Error for Refusal {}

type Slot = (InventoryId, ResourceId);

/// Quantités engagées par un travail, regroupées par stock.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reservation {
    inputs: BTreeMap<Slot, u64>,
    outputs: BTreeMap<Slot, u64>,
}

/// Forme enregistrée. Les parts réservées et promises se déduisent des travaux :
/// elles sont recalculées, et vérifiées, à la lecture.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoresImage {
    inventories: u64,
    next_reservation: u64,
    slots: Vec<SlotImage>,
    // Absente des sauvegardes de version 1 et 2.
    #[serde(default)]
    spaces: Vec<SpaceImage>,
    reservations: Vec<ReservationImage>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotImage {
    inventory: InventoryId,
    resource: ResourceId,
    capacity: u64,
    total: u64,
    /// Place prise par une unité, si ce n'est pas 1.
    unit_space: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpaceImage {
    inventory: InventoryId,
    capacity: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReservationImage {
    id: ReservationId,
    inputs: Vec<Line>,
    outputs: Vec<Line>,
}

impl From<Stores> for StoresImage {
    fn from(stores: Stores) -> Self {
        let lines = |amounts: BTreeMap<Slot, u64>| {
            amounts
                .into_iter()
                .map(|((inventory, resource), amount)| Line::new(inventory, resource, amount))
                .collect()
        };
        Self {
            inventories: stores.inventories,
            next_reservation: stores.next_reservation,
            slots: stores
                .slots
                .into_iter()
                .map(|((inventory, resource), balance)| SlotImage {
                    inventory,
                    resource,
                    capacity: balance.capacity,
                    total: balance.total,
                    unit_space: stores.unit_spaces.get(&(inventory, resource)).copied(),
                })
                .collect(),
            spaces: stores
                .spaces
                .into_iter()
                .map(|(inventory, capacity)| SpaceImage { inventory, capacity })
                .collect(),
            reservations: stores
                .reservations
                .into_iter()
                .map(|(id, job)| ReservationImage {
                    id,
                    inputs: lines(job.inputs),
                    outputs: lines(job.outputs),
                })
                .collect(),
        }
    }
}

impl TryFrom<StoresImage> for Stores {
    type Error = Refusal;

    fn try_from(image: StoresImage) -> Result<Self, Refusal> {
        let mut stores = Self {
            inventories: image.inventories,
            next_reservation: image.next_reservation,
            ..Self::default()
        };
        for slot in image.slots {
            stores.open(slot.inventory, slot.resource, slot.capacity, slot.total)?;
            if let Some(size) = slot.unit_space {
                stores.set_unit_space(slot.inventory, slot.resource, size)?;
            }
        }
        for space in image.spaces {
            stores.limit_space(space.inventory, space.capacity)?;
        }
        for saved in image.reservations {
            if saved.id.0 >= stores.next_reservation || stores.reservations.contains_key(&saved.id) {
                return Err(Refusal::UnknownReservation(saved.id));
            }
            let job = stores.plan(&saved.inputs, &saved.outputs)?;
            stores.engage(saved.id, job);
        }
        Ok(stores)
    }
}

/// Tous les stocks d'un monde. L'ordre interne ne dépend que des identifiants.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoresImage", into = "StoresImage")]
pub struct Stores {
    inventories: u64,
    slots: BTreeMap<Slot, Balance>,
    /// Place commune des lieux qui en ont une.
    spaces: BTreeMap<InventoryId, u64>,
    /// Place prise par une unité, quand ce n'est pas 1.
    unit_spaces: BTreeMap<Slot, u64>,
    reservations: BTreeMap<ReservationId, Reservation>,
    next_reservation: u64,
}

impl Stores {
    /// Crée un lieu vide, qui n'accepte encore aucune ressource.
    ///
    /// # Errors
    /// Refuse quand tous les identifiants sont utilisés.
    pub fn add_inventory(&mut self) -> Result<InventoryId, Refusal> {
        let id = InventoryId(self.inventories);
        self.inventories = self.inventories.checked_add(1).ok_or(Refusal::Overflow)?;
        Ok(id)
    }

    /// Accepte une ressource dans un lieu, avec une capacité et un stock de départ.
    ///
    /// # Errors
    /// Refuse un lieu inconnu, une ressource déjà acceptée ou un stock trop grand.
    pub fn open(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
        initial: u64,
    ) -> Result<(), Refusal> {
        if inventory.0 >= self.inventories {
            return Err(Refusal::UnknownInventory(inventory));
        }
        if self.slots.contains_key(&(inventory, resource)) {
            return Err(Refusal::AlreadyStored(inventory, resource));
        }
        if initial > capacity {
            return Err(Refusal::NotEnoughRoom {
                needed: Line::new(inventory, resource, initial),
                room: capacity,
            });
        }
        self.check_space(&BTreeMap::from([((inventory, resource), initial)]))?;
        self.slots.insert(
            (inventory, resource),
            Balance {
                total: initial,
                reserved: 0,
                promised: 0,
                capacity,
            },
        );
        Ok(())
    }

    /// Change la capacité d'un stock. Zéro ferme un stock vide : plus rien n'y entre.
    ///
    /// # Errors
    /// Refuse un stock inconnu, ou une capacité trop petite pour ce qui s'y trouve ou y
    /// est attendu.
    pub fn set_capacity(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        capacity: u64,
    ) -> Result<(), Refusal> {
        let slot = (inventory, resource);
        let balance = self.find(slot)?;
        let held = balance.total + balance.promised;
        if held > capacity {
            return Err(Refusal::NotEnoughRoom {
                needed: Line::new(inventory, resource, held),
                room: capacity,
            });
        }
        if let Some(balance) = self.slots.get_mut(&slot) {
            balance.capacity = capacity;
        }
        Ok(())
    }

    /// Donne à un lieu une place commune à toutes ses ressources, en plus de la
    /// capacité de chacune. Peut aussi changer cette place.
    ///
    /// # Errors
    /// Refuse un lieu inconnu, ou une place trop petite pour ce qui s'y trouve ou
    /// y est attendu.
    pub fn limit_space(&mut self, inventory: InventoryId, capacity: u64) -> Result<(), Refusal> {
        if inventory.0 >= self.inventories {
            return Err(Refusal::UnknownInventory(inventory));
        }
        fits(inventory, self.used_space(inventory, None), capacity)?;
        self.spaces.insert(inventory, capacity);
        Ok(())
    }

    /// Fixe la place prise par une unité d'une ressource dans un lieu. Vaut 1 au
    /// départ. Sans effet tant que le lieu n'a pas de place commune.
    ///
    /// # Errors
    /// Refuse un stock inconnu, ou une valeur qui ferait déborder le lieu.
    pub fn set_unit_space(
        &mut self,
        inventory: InventoryId,
        resource: ResourceId,
        size: u64,
    ) -> Result<(), Refusal> {
        let slot = (inventory, resource);
        self.find(slot)?;
        if let Some(&capacity) = self.spaces.get(&inventory) {
            fits(
                inventory,
                self.used_space(inventory, Some((resource, size))),
                capacity,
            )?;
        }
        if size == 1 {
            self.unit_spaces.remove(&slot);
        } else {
            self.unit_spaces.insert(slot, size);
        }
        Ok(())
    }

    /// Lit la place commune d'un lieu, s'il en a une.
    pub fn space(&self, inventory: InventoryId) -> Option<Space> {
        let capacity = *self.spaces.get(&inventory)?;
        let used = u64::try_from(self.used_space(inventory, None)).unwrap_or(capacity);
        Some(Space { capacity, used })
    }

    fn unit_space(&self, slot: Slot) -> u64 {
        self.unit_spaces.get(&slot).copied().unwrap_or(1)
    }

    /// Place prise dans un lieu, en essayant une autre taille pour une ressource.
    fn used_space(&self, inventory: InventoryId, trial: Option<(ResourceId, u64)>) -> u128 {
        let all = (inventory, ResourceId(0))..=(inventory, ResourceId(u64::MAX));
        self.slots
            .range(all)
            .map(|(&slot, balance)| {
                let size = match trial {
                    Some((resource, size)) if resource == slot.1 => size,
                    _ => self.unit_space(slot),
                };
                // Présent et promis restent sous la capacité : leur somme tient sur 64 bits.
                u128::from(balance.total + balance.promised) * u128::from(size)
            })
            .fold(0, u128::saturating_add)
    }

    /// Vérifie que des entrées, groupées par lieu, tiennent dans la place commune.
    fn check_space(&self, outputs: &BTreeMap<Slot, u64>) -> Result<(), Refusal> {
        if self.spaces.is_empty() {
            return Ok(());
        }
        let mut needs = BTreeMap::<InventoryId, u128>::new();
        for (&slot, &amount) in outputs {
            let need = needs.entry(slot.0).or_default();
            *need = need.saturating_add(u128::from(amount) * u128::from(self.unit_space(slot)));
        }
        for (inventory, needed) in needs {
            if let Some(space) = self.space(inventory) {
                fits(inventory, needed, space.free())?;
            }
        }
        Ok(())
    }

    /// Lit l'état d'un stock.
    pub fn balance(&self, inventory: InventoryId, resource: ResourceId) -> Option<Balance> {
        self.slots.get(&(inventory, resource)).copied()
    }

    /// Nombre de travaux engagés.
    pub fn pending(&self) -> usize {
        self.reservations.len()
    }

    /// Vérifie qu'une réservation réussirait, sans rien changer.
    ///
    /// # Errors
    /// Le même refus que [`Stores::reserve`].
    pub fn check(&self, inputs: &[Line], outputs: &[Line]) -> Result<(), Refusal> {
        self.plan(inputs, outputs).map(drop)
    }

    fn plan(&self, inputs: &[Line], outputs: &[Line]) -> Result<Reservation, Refusal> {
        let (inputs, outputs) = (group(inputs)?, group(outputs)?);
        if inputs.is_empty() && outputs.is_empty() {
            return Err(Refusal::ZeroAmount);
        }
        for (&slot, &amount) in &inputs {
            self.check_stock(slot, amount)?;
        }
        for (&slot, &amount) in &outputs {
            self.check_room(slot, amount)?;
        }
        self.check_space(&outputs)?;
        Ok(Reservation { inputs, outputs })
    }

    /// Réserve ensemble des entrées et la place des sorties. Les lignes d'un même
    /// stock s'additionnent. La place libérée par les entrées n'est pas comptée
    /// pour les sorties : elles sont encore là pendant le travail.
    ///
    /// # Errors
    /// Au premier manque, dans l'ordre des identifiants et entrées d'abord, rien n'est réservé.
    pub fn reserve(&mut self, inputs: &[Line], outputs: &[Line]) -> Result<ReservationId, Refusal> {
        let job = self.plan(inputs, outputs)?;
        let id = ReservationId(self.next_reservation);
        let next = self.next_reservation.checked_add(1).ok_or(Refusal::Overflow)?;

        // Tout est vérifié : plus aucun refus à partir d'ici.
        self.next_reservation = next;
        self.engage(id, job);
        Ok(id)
    }

    /// Inscrit un travail déjà vérifié par `plan`.
    fn engage(&mut self, id: ReservationId, job: Reservation) {
        self.update(&job.inputs, |balance, amount| balance.reserved += amount);
        self.update(&job.outputs, |balance, amount| balance.promised += amount);
        self.reservations.insert(id, job);
    }

    /// Indique si un engagement en cours porte exactement sur ces lignes.
    pub fn holds(&self, id: ReservationId, inputs: &[Line], outputs: &[Line]) -> bool {
        self.reservations.get(&id).is_some_and(|job| {
            group(inputs).as_ref() == Ok(&job.inputs) && group(outputs).as_ref() == Ok(&job.outputs)
        })
    }

    /// Présente chaque ressource citée, pour la lire ou la renuméroter. Deux
    /// ressources différentes doivent le rester : sinon, leurs stocks se remplacent.
    pub fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        renumber(&mut self.slots, visit);
        renumber(&mut self.unit_spaces, visit);
        for job in self.reservations.values_mut() {
            renumber(&mut job.inputs, visit);
            renumber(&mut job.outputs, visit);
        }
    }

    /// Termine un travail : consomme les entrées et fait apparaître les sorties.
    ///
    /// # Errors
    /// Refuse un engagement inconnu ou déjà clos.
    pub fn complete(&mut self, id: ReservationId) -> Result<(), Refusal> {
        let job = self.close(id)?;
        self.update(&job.inputs, |balance, amount| {
            balance.reserved -= amount;
            balance.total -= amount;
        });
        self.update(&job.outputs, |balance, amount| {
            balance.promised -= amount;
            balance.total += amount;
        });
        Ok(())
    }

    /// Annule un travail : rend les entrées et la place.
    ///
    /// # Errors
    /// Refuse un engagement inconnu ou déjà clos.
    pub fn release(&mut self, id: ReservationId) -> Result<(), Refusal> {
        let job = self.close(id)?;
        self.update(&job.inputs, |balance, amount| balance.reserved -= amount);
        self.update(&job.outputs, |balance, amount| balance.promised -= amount);
        Ok(())
    }

    /// Nombre d'unités qui entreraient encore, selon la capacité de cette ressource et
    /// la place commune du lieu. `None` : ce lieu n'accepte pas cette ressource.
    pub fn room_for(&self, inventory: InventoryId, resource: ResourceId) -> Option<u64> {
        let slot = (inventory, resource);
        let room = self.slots.get(&slot)?.room();
        let shared = self
            .space(inventory)
            .and_then(|space| space.free().checked_div(self.unit_space(slot)));
        Some(shared.map_or(room, |shared| room.min(shared)))
    }

    /// Fait entrer dans le monde ce qui tient d'une livraison, et rend la quantité
    /// entrée : zéro si ce lieu est plein ou n'accepte pas cette ressource.
    pub fn deliver(&mut self, line: Line) -> u64 {
        let room = self.room_for(line.inventory, line.resource).unwrap_or(0);
        let amount = line.amount.min(room);
        self.update(
            &BTreeMap::from([((line.inventory, line.resource), amount)]),
            |balance, amount| balance.total += amount,
        );
        amount
    }

    /// Déplace immédiatement une quantité libre vers un autre lieu.
    ///
    /// # Errors
    /// Refuse un stock ou une place insuffisants, sans rien déplacer.
    pub fn transfer(&mut self, from: Line, to: InventoryId) -> Result<(), Refusal> {
        if from.amount == 0 {
            return Err(Refusal::ZeroAmount);
        }
        if from.inventory == to {
            return Err(Refusal::SameInventory);
        }
        let (source, target) = ((from.inventory, from.resource), (to, from.resource));
        self.check_stock(source, from.amount)?;
        self.check_room(target, from.amount)?;
        self.check_space(&BTreeMap::from([(target, from.amount)]))?;
        self.shift(source, target, from.amount);
        Ok(())
    }

    /// Fait plusieurs transferts dans l'ordre donné, tous ou aucun. Chacun profite de
    /// la place et des quantités libérées par les précédents : pour échanger deux
    /// cargaisons, décharger d'abord.
    ///
    /// # Errors
    /// Rend le premier refus, calculé après les transferts qui le précèdent. Rien
    /// n'est alors déplacé.
    pub fn transfer_all(&mut self, moves: &[(Line, InventoryId)]) -> Result<(), Refusal> {
        for (index, &(line, to)) in moves.iter().enumerate() {
            if let Err(refusal) = self.transfer(line, to) {
                // Le chemin inverse ramène à des états déjà acceptés : aucun contrôle utile.
                for &(line, to) in moves[..index].iter().rev() {
                    self.shift((to, line.resource), (line.inventory, line.resource), line.amount);
                }
                return Err(refusal);
            }
        }
        Ok(())
    }

    fn shift(&mut self, source: Slot, target: Slot, amount: u64) {
        self.update(&BTreeMap::from([(source, amount)]), |balance, amount| {
            balance.total -= amount;
        });
        self.update(&BTreeMap::from([(target, amount)]), |balance, amount| {
            balance.total += amount;
        });
    }

    fn find(&self, (inventory, resource): Slot) -> Result<&Balance, Refusal> {
        if inventory.0 >= self.inventories {
            return Err(Refusal::UnknownInventory(inventory));
        }
        self.slots
            .get(&(inventory, resource))
            .ok_or(Refusal::NotStored(inventory, resource))
    }

    fn check_stock(&self, slot: Slot, amount: u64) -> Result<(), Refusal> {
        let free = self.find(slot)?.free();
        if amount > free {
            let needed = Line::new(slot.0, slot.1, amount);
            return Err(Refusal::NotEnoughStock { needed, free });
        }
        Ok(())
    }

    fn check_room(&self, slot: Slot, amount: u64) -> Result<(), Refusal> {
        let room = self.find(slot)?.room();
        if amount > room {
            let needed = Line::new(slot.0, slot.1, amount);
            return Err(Refusal::NotEnoughRoom { needed, room });
        }
        Ok(())
    }

    fn close(&mut self, id: ReservationId) -> Result<Reservation, Refusal> {
        self.reservations
            .remove(&id)
            .ok_or(Refusal::UnknownReservation(id))
    }

    /// Les stocks cités ont déjà été vérifiés et ne sont jamais supprimés.
    fn update(&mut self, amounts: &BTreeMap<Slot, u64>, change: impl Fn(&mut Balance, u64)) {
        for (slot, &amount) in amounts {
            if let Some(balance) = self.slots.get_mut(slot) {
                change(balance, amount);
            }
        }
    }
}

fn fits(inventory: InventoryId, needed: u128, free: u64) -> Result<(), Refusal> {
    if needed > u128::from(free) {
        return Err(Refusal::NotEnoughSpace {
            inventory,
            needed: u64::try_from(needed).unwrap_or(u64::MAX),
            free,
        });
    }
    Ok(())
}

fn renumber<T>(map: &mut BTreeMap<Slot, T>, visit: &mut dyn FnMut(&mut ResourceId)) {
    *map = std::mem::take(map)
        .into_iter()
        .map(|((inventory, mut resource), value)| {
            visit(&mut resource);
            ((inventory, resource), value)
        })
        .collect();
}

fn group(lines: &[Line]) -> Result<BTreeMap<Slot, u64>, Refusal> {
    let mut amounts = BTreeMap::new();
    for line in lines {
        if line.amount == 0 {
            return Err(Refusal::ZeroAmount);
        }
        let sum: &mut u64 = amounts.entry((line.inventory, line.resource)).or_default();
        *sum = sum.checked_add(line.amount).ok_or(Refusal::Overflow)?;
    }
    Ok(amounts)
}
