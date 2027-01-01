# Mesures de temps et de mémoire

Mesures du 1er janvier 2027, fin de la phase 5. Pour les refaire : `scripts/measure.sh`, ou
`scripts/measure.sh 100000` pour la série complète, qui demande plus de 4 Go de mémoire.

## Ce qu’il faut retenir

- **Systèmes périodiques** : moins de 0,2 µs par échéance, même avec 100 000 systèmes.
- **Machines qui finissent ensemble** : environ 0,2 µs par événement.
- **Machines qui finissent à des dates différentes** : de 0,2 à 0,3 µs par événement, même avec
  100 000 machines. Avec des cycles de 10 à 20 s :

| Machines | Calcul pour une seconde simulée (estimation) | Avant correction |
|---:|---:|---:|
| 1 000 | 0,03 ms | 0,2 ms |
| 10 000 | 0,4 ms | 16 ms |
| 100 000 | 4 ms | 8,6 s |

- **Machines bloquées** : chaque réexamen les parcourt encore toutes. Un grand nombre de machines
  en attente d’une ressource reste donc coûteux. Ce cas n’a pas été mesuré.
- **Sauvegardes** : environ 160 octets par système et 500 par machine. La relecture est l’étape la
  plus lente et la plus gourmande : 0,15 s pour 10 000 machines, 1,6 s et jusqu’à 4,1 Go pour 100 000.

L’estimation multiplie le coût mesuré par deux événements par cycle (une fin, un départ).

## Pistes, si une application en a besoin

1. Ne réveiller que les machines bloquées concernées par le stock, la puissance ou l’énergie qui a changé.
   Garder l’ordre de création entre elles : c’est lui qui départage.
2. Relire la sauvegarde en une fois. Aujourd’hui, `load` analyse deux fois le texte : d’abord la
   version, puis le contenu.

## Correction du 1er janvier 2027

Chaque fin de cycle faisait réexaminer toutes les machines. Le moteur n’examine plus que celles qui
n’ont pas de cycle en cours et peuvent en commencer un. Coût par événement, en ns :

| Machines | Dates | Avant | Après |
|---:|---|---:|---:|
| 1000 | ensemble | 190 (176–197) | 230 (224–239) |
| 10000 | ensemble | 194 (188–210) | 254 (249–263) |
| 1000 | étalées | 1246 (1223–2020) | 230 (221–271) |
| 10000 | étalées | 12762 (12056–15702) | 277 (243–359) |
| 100000 | étalées | 620424 (570695–695506) | 306 (298–330) |

Les machines qui finissent ensemble coûtent 20 à 30 % de plus : il faut tenir à jour la liste de celles
qui attendent. Le tableau suivant date d’avant la correction.

## Résultats

Médiane de dix essais après un essai à blanc, minimum et maximum entre parenthèses. « Ensemble » :
toutes les échéances à la même date. « Étalées » : toutes différentes.

| Objets | Nombre | Dates | Événements | ns par événement | Recherche (ns) | Sauvegarde (ko) | Sérialiser (ms) | Écrire (ms) | Relire (ms) | Mémoire max (Mo) |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| systèmes | 100 | ensemble | 500000 | 98 (97–100) | 7 | 16 | 0,04 (0,04–0,05) | 4,40 (3,87–13,06) | 0,31 (0,30–0,33) | 4 |
| systèmes | 100 | étalées | 347780 | 127 (126–130) | 7 | 16 | 0,04 (0,04–0,05) | 4,07 (3,89–4,90) | 0,32 (0,31–0,34) | 5 |
| systèmes | 1000 | ensemble | 500000 | 152 (149–160) | 16 | 158 | 0,38 (0,37–0,44) | 4,97 (4,14–6,64) | 3,52 (3,14–3,95) | 14 |
| systèmes | 1000 | étalées | 346207 | 157 (156–162) | 20 | 158 | 0,37 (0,36–0,41) | 4,96 (4,21–18,92) | 3,50 (3,20–3,65) | 13 |
| systèmes | 10000 | ensemble | 500000 | 167 (165–170) | 59 | 1588 | 4,76 (3,82–6,23) | 6,06 (5,63–6,55) | 69,34 (45,96–94,60) | 372 |
| systèmes | 10000 | étalées | 341637 | 198 (181–271) | 58 | 1588 | 3,90 (3,68–5,61) | 7,29 (6,09–12,37) | 44,40 (41,25–51,08) | 374 |
| systèmes | 100000 | ensemble | 500000 | 191 (188–198) | 79 | 15978 | 39,93 (39,52–41,19) | 10,49 (9,60–20,55) | 433,91 (423,13–484,91) | 1104 |
| systèmes | 100000 | étalées | 291669 | 157 (154–160) | 78 | 15978 | 39,49 (38,41–43,98) | 10,97 (9,63–12,22) | 418,26 (409,19–457,69) | 1097 |
| machines | 100 | ensemble | 40000 | 152 (152–154) | – | 51 | 0,23 (0,22–0,24) | 4,96 (4,03–10,07) | 1,08 (1,06–1,18) | 7 |
| machines | 100 | étalées | 300 | 271 (264–343) | – | 50 | 0,23 (0,22–0,25) | 4,94 (3,97–5,16) | 1,07 (1,05–1,21) | 7 |
| machines | 1000 | ensemble | 40000 | 178 (176–190) | – | 500 | 2,13 (2,09–2,33) | 4,99 (4,86–5,30) | 11,51 (10,73–12,36) | 37 |
| machines | 1000 | étalées | 400 | 1250 (1221–1331) | – | 487 | 2,17 (2,07–2,38) | 5,00 (4,54–5,42) | 11,70 (11,10–12,27) | 130 |
| machines | 10000 | ensemble | 40000 | 196 (192–213) | – | 4981 | 23,02 (22,13–24,60) | 6,16 (5,82–6,64) | 149,42 (126,97–197,91) | 355 |
| machines | 10000 | étalées | 400 | 11603 (11427–18353) | – | 4861 | 22,83 (21,83–28,64) | 7,37 (7,19–9,19) | 140,98 (137,81–186,23) | 1155 |
| machines | 100000 | ensemble | 200000 | 231 (226–384) | – | 50001 | 231,87 (226,61–246,69) | 36,62 (23,76–60,86) | 1583,30 (1423,09–2135,33) | 4137 |
| machines | 100000 | étalées | 400 | 620424 (570695–695506) | – | 48782 | 220,95 (218,67–231,07) | 22,53 (21,71–24,58) | 1321,09 (1244,18–3306,51) | 3120 |

## Conditions

- Apple M2 Pro, 16 Go, macOS 27.2.1, rustc 1.99.0, version optimisée. Moteur à la révision `a2e1154`.
- Un seul processus à la fois, mais la machine servait à d’autres travaux : charge de 13 à 18. Les
  minimums sont plus fiables que les maximums.
- Systèmes : environ 500 000 échéances au plus par essai, période de 10 s, ou de 10 à 20 s si elles
  sont étalées. Machines : un lieu commun toujours approvisionné, sans limite de puissance.
- Machines étalées : 200 fins de cycle seulement par essai, mesurées à partir de 10 s.
- « Recherche » : lecture de l’état d’un système. « Écrire » comprend l’attente du disque (`sync_all`).
- La mémoire est le maximum du processus entier, essais de sauvegarde et de relecture compris.
- Chaque mesure vérifie que deux exécutions donnent le même monde, et que la relecture redonne l’original.
- Aucun agent réel : à refaire en phase 6, comme le prévoient les [spécifications](specifications.md).
