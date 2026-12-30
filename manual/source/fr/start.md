# Premiers pas

## Installation

| Système | Fichier | |
| --- | --- | --- |
| macOS | `.dmg` | Ouvrez le fichier et faites glisser ripgrip dans le dossier Applications |
| Windows | `setup.exe` | Exécutez le programme d’installation |
| Linux | `.deb` ou `.AppImage` | Installez le paquet, ou rendez le fichier AppImage exécutable et lancez-le |

Pour compiler ripgrip vous-même, installez [rustup](https://rustup.rs) et exécutez la commande suivante dans le dossier du code source :

```
cargo run --release
```

## Connexion à une base de données
menu: Fichier > Sources de données
key: sources

1. Cliquez sur **Nouvelle source de données**.
2. Choisissez le type de base de données, puis saisissez l’hôte, l’utilisateur et le mot de passe. Vous pouvez aussi coller une URL de connexion.
3. Cliquez sur **Tester la connexion**. ripgrip affiche la version du serveur ou, si la connexion échoue, le message d’erreur.
4. Cliquez sur **OK**.

Pour ouvrir un fichier SQLite, faites-le glisser sur la fenêtre ou ouvrez-le avec ripgrip. Vous n’avez pas besoin de créer d’abord une source de
données.

: Pour SSH, TLS et les autres options, consultez la page [Sources de données](data-sources).

## Ouverture d’une table

Dans l’explorateur, développez la source de données et double-cliquez sur une table. Cliquez sur le nom d’une colonne pour trier les lignes, ou
double-cliquez sur une cellule pour la modifier. ripgrip enregistre vos modifications dans la base de données lorsque vous les
[envoyez](editing#submit).

## Exécution d’une requête
menu: Exécuter > Exécuter ou envoyer
key: run

Appuyez sur {console.new} pour ouvrir une console, saisissez une requête et appuyez sur {run}. ripgrip exécute l’instruction sous le curseur et ouvre
son résultat sous la console.

![Une console avec une requête et son résultat](overview)

## Recherche d’une table ou d’une commande
key: go-to commands

Appuyez sur {go-to} et saisissez une partie d’un nom pour trouver une table, une colonne, une console ou un fichier. Pour une commande ou un réglage,
appuyez sur {commands}.
