//! Marchés : marchandise contre argent, à un prix qui dépend du stock.

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use sim_resources::{InventoryId, Line, ResourceId, Stores};

use crate::Error;

/// Marché. Un identifiant n'est jamais réutilisé.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MarketId(u64);

impl MarketId {
    /// Numéro d'ordre, à partir de 0, pour un journal ou un affichage.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// Palier de prix : il s'applique à partir d'un stock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceStep {
    /// Stock du marché à partir duquel ce prix s'applique.
    pub from: u64,
    /// Argent pour [`Market::lot`] unités.
    pub price: u64,
}

/// Les deux barèmes d'un marché, par stock croissant. Un prix ne monte jamais avec le
/// stock. Sous le premier palier d'un barème, le marché ne fait pas d'offre.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prices {
    /// Ce que le marché paie quand il achète. Vide : il n'achète pas.
    pub buys: Vec<PriceStep>,
    /// Ce qu'il demande quand il vend, jamais moins que ce qu'il paie au même stock.
    /// Vide : il ne vend pas.
    pub sells: Vec<PriceStep>,
}

/// Description d'un marché. L'argent est une ressource comme une autre, rangée dans
/// un lieu qui sert de caisse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Market {
    /// Lieu qui contient la marchandise du marché.
    pub place: InventoryId,
    /// Marchandise.
    pub resource: ResourceId,
    /// Lieu qui contient l'argent du marché.
    pub till: InventoryId,
    /// Ressource qui sert de monnaie.
    pub money: ResourceId,
    /// Nombre d'unités de marchandise auquel s'appliquent les prix.
    pub lot: NonZeroU64,
    /// Barèmes.
    pub prices: Prices,
}

/// Sens d'un échange, vu par le client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// Le client vend au marché.
    Sell,
    /// Le client achète au marché.
    Buy,
}

/// Demande d'un client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trade {
    /// Marché visé.
    pub market: MarketId,
    /// Vente ou achat.
    pub side: Side,
    /// Quantité souhaitée.
    pub amount: u64,
    /// Prix le moins bon accepté, pour un lot : un minimum pour vendre, un maximum pour
    /// acheter. `None` : tout prix convient.
    pub limit: Option<u64>,
    /// Lieu de la marchandise du client.
    pub goods: InventoryId,
    /// Lieu de l'argent du client.
    pub purse: InventoryId,
    /// N'échange rien si toute la quantité ne peut pas l'être.
    pub whole: bool,
}

/// Ce qui empêche d'échanger davantage. Le premier obstacle est donné.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortfall {
    /// Le vendeur n'a pas plus de marchandise libre.
    Stock,
    /// L'acheteur n'a pas plus de place.
    Room,
    /// L'acheteur n'a pas plus d'argent libre.
    Money,
    /// Le vendeur n'a pas de place pour plus d'argent.
    MoneyRoom,
    /// Le prix suivant dépasse la limite, ou le marché ne fait pas d'offre.
    Price,
}

impl Shortfall {
    /// Clé du texte à afficher à l'utilisateur, présente dans [`crate::LOCALES`].
    pub fn key(self) -> &'static str {
        match self {
            Self::Stock => "engine.shortfall.stock",
            Self::Room => "engine.shortfall.room",
            Self::Money => "engine.shortfall.money",
            Self::MoneyRoom => "engine.shortfall.money_room",
            Self::Price => "engine.shortfall.price",
        }
    }
}

/// Résultat d'un échange, ou devis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote {
    /// Quantité échangée.
    pub amount: u64,
    /// Argent total, arrondi en faveur du marché.
    pub total: u64,
    /// Ce qui empêche d'échanger le reste. `None` : toute la demande est servie.
    pub shortfall: Option<Shortfall>,
}

/// État d'un marché à une date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarketView {
    /// Marchandise présente : elle fixe le prix.
    pub stock: u64,
    /// Marchandise non réservée, qui peut être achetée.
    pub free: u64,
    /// Place pour la marchandise.
    pub room: u64,
    /// Argent disponible.
    pub money: u64,
    /// Place pour l'argent.
    pub money_room: u64,
    /// Ce que le marché payait pour la prochaine unité, donné pour un lot.
    pub buys: Option<u64>,
    /// Ce qu'il demandait pour la prochaine unité, donné pour un lot.
    pub sells: Option<u64>,
}

impl MarketView {
    pub(crate) fn is_consistent(&self, prices: &Prices) -> bool {
        self.free <= self.stock
            && prices.is_consistent()
            && self.buys == prices.offer(Side::Sell, self.stock).map(|(price, _)| price)
            && self.sells == prices.offer(Side::Buy, self.stock).map(|(price, _)| price)
    }
}

/// Quantité présente, et quantité non réservée.
fn held(stores: &Stores, place: InventoryId, resource: ResourceId) -> (u64, u64) {
    stores
        .balance(place, resource)
        .map_or((0, 0), |balance| (balance.total, balance.free()))
}

fn room(stores: &Stores, place: InventoryId, resource: ResourceId) -> u64 {
    stores.room_for(place, resource).unwrap_or(0)
}

/// Palier qui s'applique à un stock, et stock du palier suivant.
fn step_at(steps: &[PriceStep], stock: u64) -> Option<(PriceStep, Option<u64>)> {
    let next = steps.partition_point(|step| step.from <= stock);
    let step = *steps.get(next.checked_sub(1)?)?;
    Some((step, steps.get(next).map(|step| step.from)))
}

impl Prices {
    /// Prix, et nombre d'unités auxquelles il s'applique. L'unité qui fait
    /// passer le stock de 7 à 8 a le même palier que celle qui le ramène de 8 à 7.
    fn offer(&self, side: Side, stock: u64) -> Option<(u64, u64)> {
        match side {
            Side::Sell => {
                let (step, next) = step_at(&self.buys, stock)?;
                Some((step.price, next.map_or(u64::MAX, |next| next - stock)))
            }
            Side::Buy => {
                let (step, _) = step_at(&self.sells, stock.checked_sub(1)?)?;
                Some((step.price, stock - step.from))
            }
        }
    }

    /// Vérifie l'ordre des paliers, et qu'acheter puis revendre ne rapporte jamais.
    pub fn is_consistent(&self) -> bool {
        let ordered = |steps: &[PriceStep]| {
            steps
                .windows(2)
                .all(|pair| pair[0].from < pair[1].from && pair[0].price >= pair[1].price)
        };
        let fair = |step: &PriceStep| {
            let (buys, sells) = (step_at(&self.buys, step.from), step_at(&self.sells, step.from));
            buys.zip(sells)
                .is_none_or(|((buy, _), (sell, _))| buy.price <= sell.price)
        };
        ordered(&self.buys) && ordered(&self.sells) && self.buys.iter().chain(&self.sells).all(fair)
    }
}

impl Market {
    /// Prix de la prochaine unité pour un client, donné pour un lot, quand le marché a
    /// ce stock. `None` : pas d'offre. Pour un total exact, voir [`crate::Engine::quote`].
    pub fn price(&self, side: Side, stock: u64) -> Option<u64> {
        self.prices.offer(side, stock).map(|(price, _)| price)
    }

    /// État présent, pour un échange ou une observation.
    pub(crate) fn view(&self, stores: &Stores) -> MarketView {
        let (stock, free) = held(stores, self.place, self.resource);
        MarketView {
            stock,
            free,
            room: room(stores, self.place, self.resource),
            money: held(stores, self.till, self.money).1,
            money_room: room(stores, self.till, self.money),
            buys: self.price(Side::Sell, stock),
            sells: self.price(Side::Buy, stock),
        }
    }

    fn quote(&self, trade: &Trade, stores: &Stores) -> Quote {
        self.quote_for(&self.view(stores), trade, stores)
    }

    /// Calcule un échange pour un état du marché, présent ou passé. Le client, lui, est
    /// toujours pris dans son état présent.
    fn quote_for(&self, view: &MarketView, trade: &Trade, stores: &Stores) -> Quote {
        let own = |resource| {
            let place = if resource == self.money {
                trade.purse
            } else {
                trade.goods
            };
            (held(stores, place, resource).1, room(stores, place, resource))
        };
        let (goods, purse) = (own(self.resource), own(self.money));
        let (stock, space, money, pocket) = match trade.side {
            Side::Sell => (goods.0, view.room, view.money, purse.1),
            Side::Buy => (view.free, goods.1, purse.0, view.money_room),
        };
        let most = trade.amount.min(stock).min(space);
        let mut shortfall = (most < trade.amount).then_some(if stock <= space {
            Shortfall::Stock
        } else {
            Shortfall::Room
        });
        // Argent multiplié par la taille du lot : rien n'est arrondi avant la fin.
        let lot = u128::from(self.lot.get());
        let rounding = if trade.side == Side::Sell { lot - 1 } else { 0 };
        let budget = u128::from(money.min(pocket)) * lot + rounding;
        let mut level = view.stock;
        let (mut amount, mut value) = (0, 0_u128);
        while amount < most {
            let offer = self
                .prices
                .offer(trade.side, level)
                .filter(|(price, _)| match trade.side {
                    Side::Sell => trade.limit.is_none_or(|limit| *price >= limit),
                    Side::Buy => trade.limit.is_none_or(|limit| *price <= limit),
                });
            let Some((price, span)) = offer else {
                shortfall = Some(Shortfall::Price);
                break;
            };
            let wanted = span.min(most - amount);
            let payable = (budget - value)
                .checked_div(price.into())
                .map_or(wanted, |units| {
                    u64::try_from(units).map_or(wanted, |units| units.min(wanted))
                });
            amount += payable;
            value += u128::from(payable) * u128::from(price);
            if payable < wanted {
                shortfall = Some(if money <= pocket {
                    Shortfall::Money
                } else {
                    Shortfall::MoneyRoom
                });
                break;
            }
            level = match trade.side {
                Side::Sell => level.saturating_add(payable),
                Side::Buy => level - payable,
            };
        }
        if trade.whole && amount < trade.amount {
            (amount, value) = (0, 0);
        }
        let total = match trade.side {
            Side::Sell => value / lot,
            Side::Buy => value.div_ceil(lot),
        };
        Quote {
            amount,
            // Le budget, qui tient sur 64 bits, borne toujours le total.
            total: u64::try_from(total).unwrap_or(u64::MAX),
            shortfall,
        }
    }
}

/// Tous les marchés, dans l'ordre de leur création.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Markets {
    entries: Vec<Market>,
}

impl Markets {
    pub(crate) fn add(&mut self, market: Market, stores: &Stores) -> Result<MarketId, Error> {
        check(&market, stores)?;
        // Un identifiant par marché en mémoire : 64 bits suffisent toujours.
        let id = MarketId(self.entries.len() as u64);
        self.entries.push(market);
        Ok(id)
    }

    pub(crate) fn get(&self, id: MarketId) -> Option<&Market> {
        self.entries.get(usize::try_from(id.0).ok()?)
    }

    pub(crate) fn are_consistent(&self, stores: &Stores) -> bool {
        self.entries.iter().all(|market| check(market, stores).is_ok())
    }

    /// Remplace des barèmes déjà vérifiés. Indique s'ils ont changé.
    pub(crate) fn set_prices(&mut self, id: MarketId, prices: Prices) -> bool {
        let market = usize::try_from(id.0)
            .ok()
            .and_then(|index| self.entries.get_mut(index));
        market.is_some_and(|market| {
            let changed = market.prices != prices;
            market.prices = prices;
            changed
        })
    }

    /// Vérifie ce qui ne dépend pas de la date d'un échange.
    pub(crate) fn check(&self, trade: &Trade) -> Result<&Market, Error> {
        let market = self.get(trade.market).ok_or(Error::UnknownMarket)?;
        // Un lieu commun recevrait à la fois la marchandise et l'argent.
        let own = [market.place, market.till];
        if own.contains(&trade.goods) || own.contains(&trade.purse) {
            return Err(Error::InvalidTrade);
        }
        Ok(market)
    }

    pub(crate) fn quote(&self, trade: &Trade, stores: &Stores) -> Result<Quote, Error> {
        Ok(self.check(trade)?.quote(trade, stores))
    }

    /// Calcule un échange d'après un état passé et les barèmes de cette date.
    pub(crate) fn estimate(
        &self,
        trade: &Trade,
        view: &MarketView,
        prices: &Prices,
        stores: &Stores,
    ) -> Result<Quote, Error> {
        let market = Market {
            prices: prices.clone(),
            ..self.check(trade)?.clone()
        };
        Ok(market.quote_for(view, trade, stores))
    }

    /// Échange ce qui peut l'être. La marchandise et l'argent bougent ensemble.
    pub(crate) fn trade(&self, trade: &Trade, stores: &mut Stores) -> Option<Quote> {
        let market = self.check(trade).ok()?;
        let quote = market.quote(trade, stores);
        let goods = |from, to| (Line::new(from, market.resource, quote.amount), to);
        let money = |from, to| (Line::new(from, market.money, quote.total), to);
        let mut moves = match trade.side {
            Side::Sell => vec![goods(trade.goods, market.place), money(market.till, trade.purse)],
            Side::Buy => vec![money(trade.purse, market.till), goods(market.place, trade.goods)],
        };
        moves.retain(|(line, _)| line.amount > 0);
        if !moves.is_empty() {
            // Le devis tient compte de chaque stock et de chaque place.
            let moved = stores.transfer_all(&moves);
            debug_assert!(moved.is_ok(), "{moved:?}");
            moved.ok()?;
        }
        Some(quote)
    }

    pub(crate) fn visit_resources(&mut self, visit: &mut dyn FnMut(&mut ResourceId)) {
        for market in &mut self.entries {
            visit(&mut market.resource);
            visit(&mut market.money);
        }
    }
}

fn check(market: &Market, stores: &Stores) -> Result<(), Error> {
    if market.resource == market.money || !market.prices.is_consistent() {
        return Err(Error::InvalidMarket);
    }
    let stored = |place, resource| stores.balance(place, resource).is_some();
    if stored(market.place, market.resource) && stored(market.till, market.money) {
        Ok(())
    } else {
        Err(Error::UnknownStock)
    }
}
