# Contrat d’architecture entre le moteur, les applications et les éditeurs

Le moteur est indépendant de toute application. Une application cliente, par exemple
un jeu, une simulation pédagogique ou un outil de calcul, connaît le moteur. Le moteur
ne connaît aucune application : ni dépendance, ni contenu, ni règle propre à un univers.
Chaque application décrit son usage du moteur dans son propre dépôt.

Les règles de conception s’appliquent dès maintenant. Les interfaces proposées ci-dessous
sont des demandes d’évolution, à réaliser selon les [phases du moteur](specifications.md).

Voir [le graphe cible et les trois interfaces](contenus-editeurs.md) et
[les fichiers d’exemple](../examples/content/README.md).

## 1. Partir des besoins génériques

Un décideur engage souvent des moyens avant de connaître la demande ou le prix final.
Il faut distinguer le stock physique, la part déjà engagée, la disponibilité future
et les renseignements accessibles au décideur.

| Besoin | Mécanisme demandé |
|---|---|
| Prévoir | Observations datées, origine, destinataire et mémoire |
| Réserver | Capacités, engagements exclusifs, compétences et disponibilités |
| Transformer | Nomenclatures, cycles, pertes, usure et maintenance |
| Acheminer | Départ, transit, arrivée et preuve de livraison |
| Arbitrer | Transactions atomiques, contrats, organisations et propriété |
| Exploiter | Énergie, température, besoins, avaries, priorités et reprise |

Une application consomme les bibliothèques Rust du workspace. Le paquet utilisable
est aujourd’hui **sim_engine**. Un mécanisme entre dans le moteur s’il reste vrai
quand on change d’univers. La réutilisation commence par un test de contrat
dans chaque application.

## 2. Vérification avant développement

Lire le [code de la façade](../crates/sim_engine/src/lib.rs), le
[noyau](../crates/sim_core/src/lib.rs), leurs tests et le manifeste Cargo réellement
résolu. Dater le relevé, consigner le résultat et classer chaque partie de la demande.
Une fonctionnalité complète peut relever de plusieurs catégories.

| Catégorie | Propriétaire et critère |
|---|---|
| A · Moteur | Une règle reste vraie quand on change d’univers. Exemple : un transfert conserve la quantité. |
| B · Extension | L’application calcule une décision ou une contrainte propre à son monde. Exemple : classer des commandes ou choisir une trajectoire. |
| C · Contenu | Une définition nommée réutilise un comportement existant. Exemple : une recette ou un modèle de machine. |
| D · Scénario | L’auteur choisit les instances de départ, les contraintes et la victoire. |
| E · Rendu | La vue transforme une projection en images et animations. |
| F · Interface et entrées | Le client traduit les gestes en intentions, affiche les refus et les observations autorisées. |
| G · Outils | L’éditeur modifie les documents et appelle le même validateur et le même pilote que l’application. |

La simulation de l’application assemble A et B, charge C et D et possède l’état de partie.
La CLI dépend de cet assemblage. Les futurs clients Bevy dépendent de la même
façade via E et F. Les outils G peuvent charger et tester une partie sans démarrer
le rendu. Le serveur pourra remplacer le pilote local en conservant les commandes datées.
Ni les entrées, ni le rendu, ni les éditeurs ne reçoivent un accès mutable au monde actif.

### Inventaire vérifié le 1er janvier 2027

- sim_units fournit Mass, Power et Energy. sim_resources fournit Stores avec
  add_inventory, open, balance, reserve, complete, release et transfer.
  sim_content fournit Catalog::load. Ces bibliothèques ne sont pas encore reliées
  à l’horloge de sim_engine : ce sera l’assemblage de la phase 3.
- sim_core définit SimTime, SimDuration, Sequence, Phase et Scheduler<T>.
  L’agenda bas niveau permet la programmation ponctuelle. Celui du moteur est privé.
- sim_engine fournit Engine::new, register, submit, enabled, now, pause, resume,
  is_paused, step, set_speed, drive et run_until. La seule commande est
  Command::SetEnabled. Les faits observables sont Tick, EnabledChanged et
  ScheduleExhausted. Une date égale à now est clôturée. Le premier appel périodique
  survient après une période. Une désactivation conserve la cadence.
- Le rappel reçoit la date et le fait. Il peut alimenter un journal local de test.
  Il ne peut pas emprunter de nouveau le moteur en écriture. Un rendez-vous isolé,
  une commande métier, une lecture des stocks ou une sauvegarde exigent une extension.

## 3. Registre des demandes d’évolution

Toutes les lignes suivantes sont proposées. Les verbes et signatures abrégées
expriment des contrats à tester. Vérifier de nouveau la façade avant chaque chantier.
Pour toute nouvelle demande, indiquer ici le besoin et son appelant, l’équivalent
recherché, la justification A–G, les entrées, retours, erreurs, effets de bord,
conséquences pour les applications, preuve attendue, phase et statut. À la livraison,
lier le code, la version et les tests puis retirer le double de test correspondant.

| Demande | Interface proposée et invariant | Preuve |
|---|---|---|
| MC-01 · Phase 2 · livré dans sim_resources | Définir les quantités typées, consulter total, réservé et libre, réserver une entrée et une place de sortie, libérer ou transférer atomiquement. Retourner un identifiant de réservation ou un refus précis. | Deux ordres se disputent la dernière pièce. Deux chargements se disputent la dernière place d’une cuve. Un seul engagement réussit. |
| MC-02 · Phase 3 | Programmer une échéance unique et renvoyer un jeton révocable. Annuler par jeton, refuser une date clôturée et ignorer une ancienne génération invalidée. | Une opération annulée ne livre rien. Une arrivée replanifiée invalide l’ancienne. |
| MC-03 · Phase 3 | Calculer les besoins nets depuis recettes et stocks libres. Démarrer un cycle validé et consulter son bilan matière, puissance, énergie, pertes et motif d’arrêt. | Assembler puis démonter un produit. Raffiner un lot puis comptabiliser les résidus. |
| MC-04 · Phases 2 à 5 · commencé, lecture des ressources dans sim_content | Décrire, lire, valider, résoudre et réécrire un catalogue typé. Instancier un scénario validé. Renvoyer les diagnostics structurés et le manifeste résolu. | Ajouter une recette ou un équipement compatible au même binaire. Un fichier invalide échoue de façon identique dans l’application et l’éditeur. |
| MC-05 · Phases 4 et 5 | Capturer, restaurer, journaliser les commandes acceptées et rejetées, rejouer et comparer les états à une date. Inclure les extensions versionnées. | Reprendre un assemblage ou un trajet en cours sans doubler une échéance. |
| MC-06 · Phase 6 | Réserver un transport, partir, livrer, consulter la cargaison. Associer débits et crédits indivisibles à une opération. | Une caisse en route est indisponible. Une vente partielle crédite uniquement la masse acceptée. |
| MC-07 · Phase 6 | Affecter un agent selon compétence, calendrier et besoins. Enregistrer observation, source, émission, réception et accès. | Une information non reçue reste invisible. Un agent occupé ne prend aucun autre poste exclusif. |
| MC-08 · Phase 6 | Allouer puissance et stockage par priorité, intégrer chaleur, pertes et maintenance. Signaler les limitations au système producteur. | Un atelier déleste un poste. Un refroidissement défaillant réduit la production avant les fonctions prioritaires. |
| MC-09 · Au premier enchaînement de scénarios | Évaluer des conditions sur une vue clôturée et soumettre des commandes datées. Exposer les étapes de campagne et leurs résultats. | Créer un nouvel enchaînement par fichiers et comparer deux rejeux. |

Si une interface manque, isoler le besoin dans un adaptateur local au consommateur.
Un double déterministe réservé aux tests fournit uniquement les réponses du cas
d’essai. Documenter sa suppression avec le numéro MC correspondant. Le flux de
production doit refuser explicitement une capacité indisponible. Avant de proposer
une nouvelle crate, vérifier si une fonction ou un module dans la crate propriétaire suffit.

## 4. Contenus, scénarios et éditions

**TOML** est le format canonique proposé pour les contenus et scénarios. JSON
sert aux échanges avec les outils et à l’export éventuel des schémas.
Toute introduction de RON exigera un exemple où TOML devient insuffisant.
Prévoir Serde pour les structures de lecture après examen des dépendances.
Garder les structures de fichier séparées des types runtime. Comparer un éditeur
de document TOML conservant les commentaires à une réécriture complète sur un
fichier annoté avant de choisir la bibliothèque d’édition.

Un paquet déclare identifiant, version, auteur, description, version minimale
du moteur, dépendances versionnées, définitions fournies et surcharges permises.
Charger les dépendances avant les consommateurs, départager les paquets prêts
par identifiant lexical et rejeter cycles, références manquantes, versions
incompatibles et doublons. Une surcharge déclare la cible, sa version attendue
et les propriétés autorisées. Deux écritures concurrentes sur une propriété
nécessitent un ordre de remplacement explicite, sinon le chargement échoue.

Les clés persistantes suivent la forme namespace:nom en caractères ASCII minuscules,
chiffres et tirets bas. Chaque partie commence par une lettre. Une clé désigne
une seule définition dans le catalogue assemblé. La traduction utilise une clé
distincte. Résoudre toutes les références après collecte et tri des clés, puis
attribuer des identifiants internes typés. Une sauvegarde conserve les clés,
les versions des paquets, la correspondance des instances et les définitions
résolues. Un renommage exige une migration.

| Document | Contenu et durée de vie |
|---|---|
| Définition | Données immuables partagées. Une machine définit puissance, capacités, recettes admises, durée de vie et entretien. |
| Scénario | Identité, description, auteur, version, difficulté, paquets requis, origine calendaire, graine, monde, instances, relations, technologies, contraintes, calendrier, objectifs principaux et secondaires, victoire et défaite. |
| Surcharge | Appliquer les changements autorisés sur une copie locale des seules définitions concernées avant validation finale. Conserver intact le catalogue source. |
| Partie | Chaque machine possède son ID d’instance, sa référence de définition, sa position, son propriétaire, son usure, sa température, ses stocks et son cycle. |
| Campagne | Enchaînement de scénarios référencés avec conditions de passage et liste explicite des états transmis. |
| Sauvegarde | Image cohérente de la partie, incluant progression de campagne, agenda, engagements, états aléatoires, versions et position de rejeu. |

Externaliser ressources, matériaux, propriétés physiques, objets et composants,
produits, machines, bâtiments, recettes, procédés, transports, stockage, énergie,
thermique, métiers, compétences, besoins, populations, organisations, technologies
et recherche. Inclure économie, équilibrage, difficultés, événements, missions,
objectifs, textes traduits et références visuelles et sonores. Les identifiants
de chaque application appartiennent à ses fichiers. Ajouter un assemblage de comportements
existants doit fonctionner avec le même exécutable.

### Contrat des éditeurs

À chaque type livré correspond un schéma versionné, une notice, des valeurs par
défaut explicites, un exemple chargeable et des tests de lecture et d’écriture.
Le module propriétaire expose les propriétés éditables, unités, bornes, valeurs
possibles, références compatibles, descriptions et regroupements de formulaire.
Les éditeurs de ressources, matériaux, machines, recettes, bâtiments, personnages,
technologies, cartes, scénarios, missions, événements et campagnes interrogent
ce registre commun. Une extension fournit son propre schéma via le même assemblage.
Exporter ces métadonnées permettra de générer les formulaires et schémas externes.

Le chargeur conserve les positions source et contrôle successivement syntaxe,
types, unités, bornes, références, dépendances, cohérence métier et compatibilité
des versions. Vérifier la lisibilité de l’enveloppe de version avant le décodage.
Après surcharge, revalider toutes les contraintes affectées. Regrouper les erreurs
indépendantes dans un ordre stable par fichier, position et propriété.
Exemple de diagnostic attendu :

> recettes.toml, ligne 8, colonne 12 · recipes[0].duration_s = 0.
> La durée d’un cycle doit être positive. Choisir au moins 1 seconde pour ce champ entier.

La commande cible `validate` de la CLI doit vérifier l’ensemble des paquets et
scénarios sans créer de partie, retourner un statut non nul au premier bilan invalide
et proposer une sortie JSON aux outils. L’éditeur appelle les mêmes fonctions de
lecture, modification, validation et écriture. Tester qu’une édition d’un champ
préserve les commentaires et la mise en forme des champs voisins. Pour une
prévisualisation, instancier une partie isolée et utiliser le pilote accéléré.
Les opérations CLI prévues couvrent aussi démarrage, avance, sauvegarde, reprise,
inspection et rejeu sans Bevy.

## 5. Règles déclaratives et reproductibilité

Une définition comporte une clé, un déclencheur, une condition composée (ET, OU,
NON), des actions ordonnées, une priorité, une cadence, une probabilité rationnelle,
un délai et une politique de répétition. Les domaines exposent les prédicats
autorisés sur dates, seuils et franchissements, pannes, découvertes, production,
compétences, températures ou soldes. Chaque action construit une commande contrôlée
pour un mouvement de stock, une création, un changement de paramètre autorisé,
une mission, une notification, une découverte, une relation, une nouvelle échéance
ou une fin de partie. La commande de résultat de partie relève de l’application.

Après clôture de t, évaluer sur une même vue les règles concernées par les faits.
Trier par priorité croissante, clé et numéro d’occurrence. Tirer au plus une fois
par occurrence avec un flux reproductible propre à la règle. Soumettre les actions
dans l’ordre déclaré pour une date strictement future. Un délai nul reporte à la
prochaine nanoseconde représentable. Refuser les débordements. Vérifier lors de
l’exécution les ressources encore libres, journaliser chaque refus et réserver
une commande atomique aux actions indivisibles. Départager deux fins de partie
contradictoires par la première commande valide et verrouiller le résultat.

Refuser les cycles inconditionnels sans borne lors du chargement. Fixer un plafond
d’actions par date et de descendants par chaîne causale, conservé dans la sauvegarde.
À dépassement, suspendre la chaîne et signaler ses identifiants. Tester une boucle
A → B → A et deux règles concurrentes sur le dernier article. Évaluer le besoin
de scripts seulement après avoir identifié une règle impossible à exprimer.

## 6. Ordre d’intégration

1. Conserver les références analytiques existantes et tester les calendriers sans écran.
2. En phase 2, livrer MC-01 avec un cas discret et un cas de masse continue. Définir les
   premiers schémas MC-04 avec leurs contraintes dès l’apparition des types.
3. En phase 3, traiter MC-02 et MC-03. La réservation
   transactionnelle et les fins de travaux servent à tous les domaines.
4. En phases 4 et 5, éprouver MC-04 et MC-05 sur le scénario industriel, puis
   vérifier l’aller-retour éditeur, CLI et partie à partir d’un contenu modifié.
5. Introduire MC-06 à MC-09 selon la première application qui les requiert.
   Vérifier à chaque livraison que le contrat reste générique, avec un second cas d’essai.
