# Premiers pas
De la fenêtre vide au premier résultat.

## Installer

| Système | Fichier | |
| --- | --- | --- |
| macOS | `.dmg` | L’ouvrir et glisser ripgrip dans Applications |
| Windows | `setup.exe` | L’exécuter |
| Linux | `.deb` ou `.AppImage` | Installer le paquet, ou rendre l’AppImage exécutable et la lancer |

Avec [rustup](https://rustup.rs), vous pouvez aussi compiler ripgrip vous-même :

```
cargo run --release
```

## Se connecter à une base de données
menu: Fichier > Sources de données
key: sources

1. Cliquez sur **Nouvelle source de données**.
2. Choisissez le type de base. Indiquez l’hôte, l’utilisateur et le mot de passe, ou collez une URL complète.
3. Cliquez sur **Tester la connexion**. La version du serveur s’affiche, ou la raison de l’échec.
4. Cliquez sur **OK**.

Un fichier SQLite n’a pas besoin de source de données. Déposez-le sur la fenêtre, ou ouvrez-le avec ripgrip.

: SSH, TLS et les autres options sont décrits dans [Sources de données](data-sources).

## Consulter une table

Dans l’explorateur, à gauche, ouvrez la source de données et double-cliquez sur une table. Un clic sur un nom de colonne trie, un clic
sur une cellule la sélectionne, un double-clic la modifie. Rien n’est écrit avant l’[envoi](editing#submit).

## Exécuter une requête
menu: Exécuter > Exécuter ou envoyer
key: run

{console.new} ouvre une console. Écrivez une requête et appuyez sur {run}.

```sql
> SELECT city, count(*)
> FROM customers
> GROUP BY city;|>

SELECT * FROM orders;
```

Le cadre vert montre ce qui sera exécuté : l’instruction sous le curseur. Le résultat s’ouvre en dessous.

## Tout retrouver
key: go-to commands

{go-to} trouve les tables, colonnes, consoles et fichiers d’après une partie de leur nom. {commands} trouve les commandes et les réglages,
avec leurs raccourcis.
