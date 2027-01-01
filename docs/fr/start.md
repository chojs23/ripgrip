# Premiers pas

## Installer ripgrip

| Système | Téléchargement | |
| --- | --- | --- |
| macOS | [Puce Apple](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-arm64.dmg), [Intel](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-macos-x86_64.dmg) | Ouvrez le fichier et faites glisser ripgrip dans le dossier Applications |
| Windows | [.exe](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64-setup.exe), [.zip](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-windows-x64.zip) | Exécutez le programme d’installation, ou décompressez le fichier .zip et lancez `ripgrip.exe` |
| Linux | [.deb](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.deb), [.AppImage](https://github.com/chojs23/ripgrip/releases/latest/download/ripgrip-linux-x86_64.AppImage) | Installez le paquet, ou rendez le fichier AppImage exécutable et lancez-le |

Sous macOS, vous pouvez aussi installer ripgrip avec [Homebrew](https://brew.sh) :

```
brew install --cask chojs23/tap/ripgrip
```

ripgrip n’est pas notarisé par Apple. Homebrew supprime l’attribut de quarantaine de l’application : l’avertissement de sécurité ci-dessous ne s’affiche donc pas.

À la première ouverture, macOS et Windows affichent un avertissement de sécurité. Pour ouvrir ripgrip :

- macOS : dans Réglages Système > Confidentialité et sécurité, cliquez sur « Ouvrir quand même ».
- Windows : cliquez sur « Informations complémentaires », puis sur « Exécuter quand même ».

Pour compiler ripgrip à partir du code source, installez [rustup](https://rustup.rs), puis exécutez la commande suivante dans le dossier du code source :

```
cargo run --release
```

## Se connecter à une base de données
menu: Fichier > Sources de données
key: sources

Pour vous connecter à une base de données, enregistrez ses informations de connexion dans une source de données.

1. Cliquez sur **Nouvelle source de données**.
2. Sélectionnez le type de base de données.
3. Saisissez l’hôte, l’utilisateur et le mot de passe. Si vous disposez d’une URL de connexion, vous pouvez la coller dans le champ **URL** à la place.
4. Cliquez sur **Tester la connexion**.
5. Cliquez sur **OK**.

Vous pouvez ouvrir un fichier SQLite ou DuckDB sans ajouter de source de données. Faites glisser le fichier sur la fenêtre, ou ouvrez-le avec ripgrip.

: Pour en savoir plus sur SSH, TLS et les autres options de connexion, consultez la page [Sources de données](data-sources).

## Ouvrir une table

Dans l’explorateur, développez la source de données, puis double-cliquez sur une table pour afficher ses données.

- Pour trier les données, cliquez sur le nom d’une colonne.
- Pour modifier une valeur, double-cliquez sur la cellule. Vos modifications sont enregistrées dans la base de données lorsque vous les [envoyez](editing#submit).

## Exécuter une requête
menu: Exécuter > Exécuter ou envoyer
key: run

1. Appuyez sur {console.new} pour ouvrir une console.
2. Saisissez une requête.
3. Appuyez sur {run}.

La requête sous le curseur est exécutée et son résultat s’affiche sous la console.

![Une console avec une requête et son résultat](overview)

## Rechercher une table ou une commande
key: go-to commands

Pour trouver une table, une colonne, une console ou un fichier, appuyez sur {go-to} et saisissez une partie de son nom. Pour trouver une commande ou un réglage, appuyez sur {commands}.
