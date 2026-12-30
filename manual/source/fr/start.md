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

Pour ouvrir un fichier SQLite, faites-le glisser sur la fenêtre ou ouvrez-le avec ripgrip. Il n’est pas nécessaire de créer d’abord une source de
données.

: SSH, TLS et les autres options sont décrits à la page [Sources de données](data-sources).

## Ouverture d’une table

Dans l’explorateur, développez la source de données et double-cliquez sur une table. Pour trier les lignes, cliquez sur le nom d’une colonne. Pour
modifier une cellule, double-cliquez dessus. Les modifications sont enregistrées dans la base de données lorsque vous les [envoyez](editing#submit).

## Exécution d’une requête
menu: Exécuter > Exécuter ou envoyer
key: run

Appuyez sur {console.new} pour ouvrir une console, saisissez une requête et appuyez sur {run}. L’instruction sous le curseur est exécutée et son
résultat s’ouvre sous la console.

![Une console avec une requête et son résultat](overview)

## Recherche d’une table ou d’une commande
key: go-to commands

Pour trouver une table, une colonne, une console ou un fichier, appuyez sur {go-to} et saisissez une partie de son nom. Pour trouver une commande ou
un réglage, appuyez sur {commands}.
