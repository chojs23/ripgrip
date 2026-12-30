# Sources de données

Une source de données est une connexion enregistrée à une base de données.

![La boîte de dialogue des sources de données, page Général](source-general)

## Ajout d’une source de données
menu: Fichier > Sources de données
key: sources

Cliquez sur **+** et choisissez le type de base de données. Si vous disposez d’une URL de connexion, collez-la dans le champ **URL**, et ripgrip
remplit les autres champs. Les URL JDBC et `mongodb+srv` fonctionnent aussi.

ripgrip enregistre les mots de passe dans le trousseau du système : Trousseaux d’accès sous macOS, Gestionnaire d’identification sous Windows, GNOME
Keyring ou KWallet sous Linux. Si vous décochez **Enregistrer les mots de passe dans le trousseau du système**, il demande le mot de passe après
chaque démarrage.

Vous pouvez attribuer une couleur à chaque source de données, par exemple le rouge aux bases de production. Tout ce qui appartient à la source de
données porte alors cette couleur.

## SSH et TLS

Si vous ne pouvez atteindre la base de données qu’à travers un autre serveur, indiquez ce serveur dans **Serveur SSH**. ripgrip utilise les mêmes
clés, le même agent et le même fichier `~/.ssh/config` que la commande `ssh`. Le serveur doit figurer parmi vos hôtes connus. Si ce n’est pas le cas,
connectez-vous-y une première fois avec `ssh` dans un terminal.

![La page SSH/TLS](source-ssh)

Si vous laissez le port SSH ou le port local vide, ripgrip en choisit un.

Sous **TLS**, choisissez le mode de chiffrement et indiquez si ripgrip doit vérifier le certificat du serveur. Vous pouvez y ajouter un certificat CA,
un certificat client et une clé client. ripgrip ne prend pas en charge les clés protégées par une phrase secrète.

## Options

Chaque source de données a ses propres options.

![La page Options](source-options)

| Option | Description |
| --- | --- |
| **Lecture seule** | Bloque toutes les instructions qui modifient les données ou la structure |
| **Demander avant de modifier** | Affiche chaque modification et l’exécute après confirmation |
| **Transactions** | Détermine si ripgrip valide chaque instruction ou si vous validez vous-même |
| **Délai de connexion** | Durée d’attente lorsqu’un serveur ne répond pas |
| **Limite de temps** | Arrête les requêtes qui dépassent cette durée. Les exports et les imports n’ont pas de limite |
| **Maintenir la connexion** | Envoie une requête à intervalles réguliers pour que les pare-feu ne ferment pas la connexion |
| **Déconnexion auto** | Ferme la connexion après la durée indiquée sans utilisation |
| **Fuseau horaire** | Fuseau horaire pour l’affichage des heures |
| **SQL de démarrage** | SQL que ripgrip exécute au début de chaque session, par exemple `SET ROLE reader` |

: La lecture seule évite les modifications accidentelles. Pour empêcher toute modification, connectez-vous avec un utilisateur de base de données sans
droit d’écriture. ripgrip enregistre le SQL de démarrage sans le chiffrer. N’y saisissez donc pas de mot de passe.

## Plusieurs bases de données sur un serveur

Une seule source de données suffit pour un serveur PostgreSQL ou SQL Server qui contient plusieurs bases de données. Choisissez les bases à afficher
[dans l’explorateur](explorer#choose-schemas).

## Requêtes sur plusieurs sources de données
where: + > Plusieurs sources de données
for: Bases de données SQL, lecture seule

Une source jointe lit les données d’autres sources de données. Vous pouvez ainsi utiliser les tables de toutes ces sources dans une même requête.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Une source jointe nommée all et une requête sur deux bases de données](joined)

Placez le nom de la source de données devant celui de la table. Si une source de données MySQL n’indique pas de base de données, écrivez
`crm.db.table`.

: Le serveur d’une table évalue les conditions qui portent sur cette table seule. ripgrip charge jusqu’à 2 000 000 de lignes par table et convertit
les nombres décimaux en nombres à virgule flottante.

## Bases de données dans AWS
where: + > Rechercher dans un compte AWS

Choisissez un profil AWS et les régions à parcourir. ripgrip affiche les bases de données RDS, Aurora, ElastiCache et DynamoDB qu’il y trouve et
ajoute celles que vous cochez. Saisissez vous-même les mots de passe et les serveurs SSH, car AWS ne les fournit pas.

## Dossiers et ordre

Créez des dossiers avec le bouton **+** de l’explorateur. Faites glisser une source de données dans un dossier, ou vers le haut ou le bas pour changer
l’ordre.

Pour partager une source de données, sélectionnez-la et appuyez sur {=secondary-c}. L’autre personne peut coller le texte copié dans son explorateur.
Ce texte ne contient pas le mot de passe.
