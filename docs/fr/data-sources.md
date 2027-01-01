# Sources de données

Une source de données contient les informations nécessaires pour se connecter à une base de données, telles que l’adresse, l’utilisateur et les options de connexion. Avant de pouvoir travailler avec une base de données, vous devez ajouter une source de données correspondante.

![La boîte de dialogue des sources de données, page Général](source-general)

## Ajouter une source de données
menu: Fichier > Sources de données
key: sources

1. Cliquez sur **+** et sélectionnez le type de base de données.
2. Saisissez les informations de connexion. Si vous collez une URL de connexion dans le champ **URL**, les autres champs sont remplis automatiquement. Les URL JDBC et `mongodb+srv` sont également prises en charge.
3. Cliquez sur **Tester la connexion** pour vérifier la connexion, puis sur **OK**.

Pour vous connecter par un socket Unix, saisissez son chemin dans **Hôte**, par exemple `/tmp` pour PostgreSQL ou `/tmp/mysql.sock` pour MySQL.

Les mots de passe sont enregistrés dans le trousseau du système d’exploitation : Trousseaux d’accès sous macOS, Gestionnaire d’identification sous Windows, GNOME Keyring ou KWallet sous Linux. Si vous décochez **Enregistrer les mots de passe dans le trousseau du système**, vous devez saisir le mot de passe à chaque démarrage de ripgrip.

Si aucun mot de passe n’est enregistré pour une source de données PostgreSQL, CockroachDB ou Redshift, celui de `~/.pgpass` est utilisé.

Vous pouvez attribuer une couleur à chaque source de données. Cette couleur apparaît sur tous les éléments qui appartiennent à la source de données.

## SSH et TLS

Si la base de données n’est accessible que par l’intermédiaire d’un autre serveur, indiquez ce serveur dans **Serveur SSH**. La connexion utilise les clés, l’agent et le fichier `~/.ssh/config` de la commande `ssh`. Si vous laissez le port SSH ou le port local vide, le port est choisi automatiquement.

![La page SSH/TLS](source-ssh)

Lors de la première connexion à un serveur SSH, l’empreinte de sa clé s’affiche. Vérifiez l’empreinte, puis cliquez sur **Se connecter**. La clé est alors enregistrée dans `~/.ssh/known_hosts`.

Dans la section **TLS**, sélectionnez le mode de chiffrement et indiquez si le certificat du serveur doit être vérifié. Si nécessaire, ajoutez un certificat CA, un certificat client et une clé client. Les clés client protégées par une phrase secrète ne sont pas prises en charge.

## Options

La page Options vous permet de configurer les réglages suivants pour chaque source de données.

![La page Options](source-options)

| Option | Description |
| --- | --- |
| **Lecture seule** | Bloque toutes les instructions qui modifient les données ou la structure |
| **Demander avant de modifier** | Affiche les instructions qui entraînent une modification et demande une confirmation avant de les exécuter |
| **Transactions** | Détermine si chaque instruction est validée automatiquement ou si vous validez manuellement |
| **Niveau d’isolation** | Le niveau d’isolation des nouvelles sessions |
| **Délai de connexion** | Durée d’attente lorsqu’un serveur ne répond pas |
| **Structure** | Détermine quand les colonnes et les index sont chargés. Avec **Noms d’abord**, ils sont chargés à l’utilisation d’une table. Avec **Automatique**, c’est le cas des bases de données de plus de 5 000 tables ou de 500 collections MongoDB |
| **Bases de données**, **Schémas** | Les noms à charger, par exemple `app_*, public`. `-*_old` exclut des noms |
| **Limite de temps** | Les requêtes qui dépassent cette durée sont arrêtées. La limite ne s’applique ni aux exports ni aux imports |
| **Maintenir la connexion** | Envoie une requête à intervalles réguliers pour que les pare-feu ne ferment pas la connexion |
| **Déconnexion auto** | Ferme les connexions restées inutilisées pendant cette durée |
| **Fuseau horaire** | Fuseau horaire dans lequel les heures sont affichées |
| **SQL de démarrage** | SQL exécuté au début de chaque session, par exemple `SET ROLE reader` |

: Pour exclure toute modification, connectez-vous avec un utilisateur de base de données sans droit d’écriture. Le SQL de démarrage est enregistré sans chiffrement. N’y saisissez donc pas de mot de passe.

## Plusieurs bases de données sur un même serveur

Si un serveur PostgreSQL ou SQL Server contient plusieurs bases de données, une seule source de données suffit. Vous pouvez [sélectionner les bases de données](explorer#choose-schemas) à afficher dans l’explorateur.

## Interroger plusieurs sources de données
where: + > Plusieurs sources de données
for: Bases de données SQL, lecture seule

Vous pouvez interroger des tables de différentes sources de données dans une même requête. Cliquez sur **+**, sélectionnez **Plusieurs sources de données** et ajoutez les sources de données. Exécutez ensuite votre requête dans une console de la nouvelle source de données.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Une source jointe nommée all et une requête sur deux bases de données](joined)

Indiquez le nom de la source de données avant celui de la table. Si aucune base de données n’est définie pour une source de données MySQL, ajoutez aussi le nom de la base, par exemple `crm.db.table`.

: Les conditions qui portent sur une seule table sont traitées par le serveur de cette table. Jusqu’à 2 000 000 de lignes sont lues par table, et les nombres décimaux sont convertis en nombres à virgule flottante.

## Fichiers SQL comme source de données
where: + > Source de données DDL
for: Bases de données SQL

Vous pouvez afficher sans base de données les tables créées par des fichiers SQL, comme les fichiers de migration d’un projet.

1. Cliquez sur **+**, sélectionnez **Source de données DDL**, puis le type de base de données pour lequel les fichiers sont écrits.
2. Cliquez sur **Ajouter un dossier…** ou **Ajouter des fichiers…** et sélectionnez les fichiers SQL.

![Une table issue de fichiers de migration et l’instruction qui la crée](ddl-data-source)

Double-cliquez sur une table pour ouvrir le fichier à l’instruction qui la crée. Lorsqu’un fichier est modifié, l’explorateur est mis à jour.

Pour enregistrer un schéma d’une base de données sous forme de fichiers SQL, faites un clic droit sur le schéma et sélectionnez **Dump vers une source de données DDL…**. Vous pourrez ensuite [comparer](compare#structure) le schéma avec les fichiers et mettre les fichiers à jour.

: Les fichiers sont lus dans l’ordre de leurs noms, par exemple `V2` avant `V10`. Les fichiers de plus de 20 Mo sont ignorés.

## Bases de données dans AWS
where: + > Rechercher dans un compte AWS

Vous pouvez rechercher des bases de données RDS, Aurora, ElastiCache et DynamoDB dans votre compte AWS et les ajouter comme sources de données.

1. Sélectionnez un profil AWS et les régions à parcourir.
2. Dans la liste, sélectionnez les bases de données à ajouter.

Vous devez saisir manuellement les mots de passe et les serveurs SSH.

## Importer des connexions
where: + > Importer des connexions

Vous pouvez importer les connexions de DBeaver et de TablePlus, ainsi que les bases de données d’un fichier Docker Compose.

1. Cliquez sur **+** et sélectionnez **Importer des connexions…**. Les connexions de DBeaver et de TablePlus présentes sur cet ordinateur sont affichées.
2. Pour importer depuis un fichier, cliquez sur **Choisir un fichier…** et sélectionnez `data-sources.json` de DBeaver, `Connections.plist` de TablePlus ou un fichier Docker Compose.
3. Sélectionnez les connexions à importer, puis cliquez sur **Importer**.

![Connexions de DBeaver et d’un fichier Docker Compose](import-connections)

Les mots de passe de DBeaver et de Docker Compose sont également importés. Pour les connexions de TablePlus, vous devez saisir les mots de passe manuellement.

## Déconnecter
where: Clic droit sur une source de données > Déconnecter
key: explorer.disconnect

Les sources de données connectées sont signalées par un point vert dans l’explorateur. Vous pouvez fermer toutes les connexions d’une source de données. Les transactions ouvertes sont annulées.

## Dossiers et ordre

Vous pouvez organiser les sources de données dans des dossiers. Cliquez sur le bouton **+** de l’explorateur pour créer un dossier, puis faites-y glisser des sources de données. Pour modifier l’ordre, faites glisser une source de données vers le haut ou vers le bas.

Pour partager les réglages d’une source de données avec une autre personne, sélectionnez la source de données et appuyez sur {=secondary-c}. Lorsque cette personne colle le texte copié dans son explorateur, la même source de données est ajoutée. Le mot de passe n’est pas copié.
