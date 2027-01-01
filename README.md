# Moteur commun

Bibliothèque de simulation déterministe en Rust stable, utilisable sans interface graphique.
Le moteur est destiné à [Deep Belt](../Deep_belt/README.md) et à [Objectif Noël](../Objectif_noel/README.md).

[Spécifications et feuille de route](docs/specifications.md) · [Exigences de niveau 3](docs/exigences.md)

[Contrats des deux jeux](docs/architecture-jeux.md) · [Contenus et éditeurs egui, web et Bevy](docs/contenus-editeurs.md) · [Exemple TOML](examples/content/README.md)

## Phase 1 · Fondations

Le workspace Cargo généré avec Copier v1.1.0 contient deux bibliothèques sans dépendance externe.

- [sim_core](crates/sim_core/src/lib.rs) définit les dates, les durées strictement positives et l’agenda.
- [sim_engine](crates/sim_engine/src/lib.rs) pilote le temps et expose les commandes, les lectures et les événements.

Pour exécuter un exemple de 30 échéances espacées de dix secondes simulées :

```bash
cargo test -p sim_engine --doc
```

Pour suivre les [tests d’intégration](crates/sim_engine/tests/timeline.rs) et ouvrir la documentation :

```bash
cargo test -p sim_engine --test timeline
cargo doc --workspace --no-deps --open
```

## Lire le fonctionnement

La date 0 représente l’état initial. Un système enregistré à cette date avec une période
de 10 s est appelé à 10 s, 20 s, 30 s, etc. Une commande de désactivation à 20 s
supprime l’appel de 20 s. Une réactivation à 25 s rend le prochain appel possible à 30 s.
La désactivation conserve les rendez-vous dans l’agenda, ce qui coûte une visite par
période même pour un système suspendu. Le premier prototype industriel utilisera des
fins de cycle ponctuelles pour les machines.

Le pilote reçoit des intervalles réels via drive. L’hôte doit lui fournir uniquement
le temps écoulé depuis son dernier appel, en excluant toute pause passée entre deux
appels. À vitesse 1/3, trois intervalles de 1 ns font avancer de 1 ns grâce au reste
entier. Changer les termes du rapport remet ce reste à zéro. run_until avance directement
à une date absolue, borne incluse. En pause, seul step avance, d’un pas de référence.
Les commandes visent une date strictement postérieure à la date courante.

### Choix Rust

L’agenda possède chaque action. Lors du retrait, pop_first transfère sa propriété
au moteur. La clé privée regroupe uniquement des entiers et des types ordonnés.
Un BTreeMap remplace le tas binaire envisagé en phase 0. Son parcours est trié
pour les futures sauvegardes et la charge utile n’a besoin d’implémenter ni Ord
ni Clone. L’insertion et le retrait coûtent O(log n). Le tas stocké dans un tableau
reste une option à mesurer si les allocations des nœuds deviennent coûteuses.

Le moteur reçoit une fonction FnMut qui peut emprunter un compteur ou un journal
et le modifier entre deux événements. L’emprunt exclusif du moteur pendant l’avance
empêche le rappel de modifier le calendrier en cours de traitement. Le compilateur
spécialise la fonction pour chaque type de rappel. Ce dispatch statique évite
une allocation par événement mais peut augmenter la taille du binaire.

Le prototype actuel émet des appels périodiques observables. Les modules métier,
la sauvegarde et le programme en ligne de commande suivent aux phases 2 à 5.

## Vérifier

Installer le crochet local avec `pre-commit install`. Les outils de couverture et
d’audit sont indiqués dans [scripts/ci.sh](scripts/ci.sh).

```bash
scripts/ci.sh controles
scripts/ci.sh couverture
scripts/ci.sh failles
```

La commande `scripts/ci.sh` exécute les trois groupes. Le minimum déclaré est
Rust 1.89. Les vérifications locales de phase 1 utilisent Rust stable 1.99.0 sur macOS ARM64.

## Licence

Copyright (C) 2027 Cédric Lacharmoise. Code publié sous licence [GPL-3.0](LICENSE) (`GPL-3.0-or-later`).
