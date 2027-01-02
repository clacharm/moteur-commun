---
nom: Simwright
resume: Bibliothèque Rust de simulation déterministe, sans écran, réutilisable par toute application.
categorie: outil
etat: en développement
niveau: 3
version: 0.1.0
prochaine_etape: adoption de la chaleur, de la puissance partagée, des marchés, des informations retardées et des jauges par Deep Belt, puis demandes suivantes des applications (équipages, contrats) ; besoins nets en pause.
verifie_le: 2027-01-02
---

# Simwright : fiche d'état

## À quoi il sert

Faire évoluer un monde simulé de façon reproductible, sans interface graphique. Le moteur est indépendant des applications qui l'utilisent.

## Où il en est

**Fait** : phases 1 à 5 sur 6 (horloge, agenda, systèmes périodiques, commandes datées, pause, pas à pas, vitesse ; unités exactes, stocks avec réservation et place commune, catalogue de ressources et de recettes, machines avec puissance et énergie limitées ou sur batterie, puissance partagée avec les recharges, chaleur et refroidissement, usure et entretien, marchés aux prix liés au stock, informations reçues en retard, seuils surveillés et jauges, capacités modifiables ; sauvegarde et reprise exacte, avec refus des fichiers abîmés ; journal des demandes, rejeu et recherche du premier écart ; lieux, machines et batteries ajoutés en cours de partie enregistrée) ; scénarios de départ en TOML (stocks, machines, commandes datées) ; priorité et taille des ordres modifiables en cours de partie, pièces gardées pour un lot bloqué ; programme en ligne de commande `simwright` pour vérifier, lancer, sauvegarder, reprendre et afficher ; textes traduits en français et en anglais, un fichier TOML par langue.

**Reste à faire** : phase 6, voir [les spécifications](specifications.md). Les pluriels et le format des nombres ne sont pas gérés par les traductions.

## Technique

Rust 1.89 au minimum, édition 2024. Point d'entrée : `simwright`. Derrière lui, dix bibliothèques dans `crates/` : `sim_core`, `sim_engine`, `sim_units`, `sim_resources`, `sim_industry`, `sim_content`, `sim_scenario`, `sim_persistence`, `sim_replay`, `sim_localization`. Programme : `crates/sim_cli`. Dépendances directes : `toml` et `serde`, plus `clap` pour le programme.

## Lancer et tester

`cargo test --workspace --locked`, et `scripts/ci.sh` pour tous les contrôles.

## Dépôts et mise en service

Dépôt public : [clacharm/simwright](https://github.com/clacharm/simwright). Aucune version publiée.

## Documents

| Document | Présent |
|---|---|
| Guide d'utilisation (personnes et agents) | oui, [USING.md](USING.md) et [API.md](API.md), en anglais |
| README | oui, [README.md](../README.md), en anglais |
| CHANGELOG | oui, [CHANGELOG.md](../CHANGELOG.md), en anglais |
| CONTRIBUTING | oui, [CONTRIBUTING.md](../CONTRIBUTING.md), en anglais |
| LICENSE | oui, GPL-3.0-or-later |

## Points à surveiller

- L'interface publique va changer.
- Un grand nombre de machines bloquées reste coûteux, car elles sont toutes réexaminées (cas non mesuré) : voir [les mesures](mesures.md).
- La branche `main` est protégée : pull request et CI verte obligatoires.
- Tests exécutés sur macOS et Linux ; Windows vérifié par compilation seulement.

## Historique de la fiche

- 2027-01-01 : création ; le projet, d'abord appelé Moteur commun, devient Simwright.
