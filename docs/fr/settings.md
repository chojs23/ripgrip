# Réglages

![La page Apparence](settings)

## Rechercher un réglage
menu: ripgrip > Réglages
key: settings

Pour trouver un réglage, saisissez un mot tel que « sombre » ou « police » dans le champ de recherche.

## Apparence

Vous pouvez modifier la langue, le zoom, le thème et les polices.

ripgrip est disponible en anglais, allemand, espagnol, français, coréen, japonais et chinois. Par défaut, la langue du système d’exploitation est utilisée.

## Thèmes #themes

Vous pouvez choisir un thème clair et un thème sombre. L’option **Mode** détermine lequel des deux est utilisé. Pour suivre le réglage du système d’exploitation, sélectionnez **Comme le système**.

Pour créer votre propre thème :

1. Dans le menu d’un thème, sélectionnez **Modifier les couleurs**.
2. Cliquez sur une couleur et choisissez-en une nouvelle. S’il s’agit d’un thème intégré, les modifications sont enregistrées dans une copie.

Pour partager un thème, sélectionnez **Exporter…** dans son menu. Pour ajouter un thème à partir d’un fichier, cliquez sur **Importer…**.

Un fichier de thème est un fichier JSON. Pour les couleurs absentes du fichier, celles de ripgrip Light ou de ripgrip Dark sont utilisées.

```json
{
  "name": "Night",
  "mode": "dark",
  "colors": {
    "surface": "#101820",
    "keyword": "#ffb454"
  }
}
```

## Raccourcis

Pour modifier un raccourci, cliquez dessus et appuyez sur les nouvelles touches. Vous pouvez attribuer plusieurs raccourcis à une commande.

![La page Raccourcis](settings-shortcuts)

Pour utiliser les raccourcis de DataGrip ou de VS Code, sélectionnez-les en haut de la page.

## Dates et nombres

Sur la page **Données**, vous pouvez choisir le format d’affichage des dates, des nombres et de NULL. Lorsque vous modifiez ou copiez des données, les valeurs d’origine sont utilisées.

## Proxy

Sur la page **Réseau**, vous pouvez configurer un proxy SOCKS5 ou HTTP. Il est utilisé pour toutes les connexions, sauf pour `localhost`. Les connexions SSH utilisent les réglages du fichier `~/.ssh/config`.

## Mises à jour #updates
menu: ripgrip > Rechercher des mises à jour

La page **Version et mises à jour** affiche la version de ripgrip et permet d’en installer une nouvelle. ripgrip recherche les nouvelles versions une fois par jour.

Pour installer automatiquement les nouvelles versions, sélectionnez **Installer automatiquement** sous **Nouvelles versions**. La mise à jour est installée quand vous quittez ripgrip.

Si vous avez installé ripgrip avec un paquet `.deb`, téléchargez la nouvelle version depuis la [page de téléchargement](start#install).

## Exporter les réglages
menu: Fichier > Exporter les réglages

Vous pouvez enregistrer vos réglages dans un fichier et les importer sur un autre ordinateur. Le fichier contient les réglages, les modèles, les sources de données et les consoles. Les mots de passe n’y figurent pas.

## Rapport de diagnostic
menu: Aide > Enregistrer un rapport de diagnostic

Vous pouvez enregistrer dans un fichier des informations qui aident à trouver la cause d’un problème. Le rapport contient les versions de ripgrip et du système d’exploitation, ainsi que les messages récents. Il ne contient ni SQL ni valeurs de données.
