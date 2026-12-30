# Sources de données

Une source de données est une connexion enregistrée à une base de données.

![La boîte de dialogue des sources de données, page Général](source-general)

## Ajout d’une source de données
menu: Fichier > Sources de données
key: sources

Cliquez sur **+** et choisissez le type de base de données. Si vous disposez d’une URL de connexion, collez-la dans le champ **URL**. ripgrip remplit
alors les autres champs. Les URL JDBC et `mongodb+srv` sont également acceptées.

Les mots de passe sont enregistrés dans le trousseau du système : Trousseaux d’accès sous macOS, Gestionnaire d’identification sous Windows, GNOME
Keyring ou KWallet sous Linux. Si vous décochez **Enregistrer les mots de passe dans le trousseau du système**, ripgrip demande le mot de passe après
chaque démarrage.

Vous pouvez attribuer une couleur à chaque source de données. Cette couleur apparaît sur tous les éléments qui appartiennent à la source de données et
permet par exemple de signaler en rouge les bases de production.

## SSH et TLS

Si la base de données n’est accessible que par l’intermédiaire d’un autre serveur, indiquez ce dernier dans **Serveur SSH**. ripgrip utilise les mêmes
clés, le même agent et le même fichier `~/.ssh/config` que la commande `ssh`. Le serveur doit figurer parmi vos hôtes connus. Si ce n’est pas le cas,
connectez-vous-y une première fois avec `ssh` dans un terminal.

![La page SSH/TLS](source-ssh)

Si vous laissez le port SSH et le port local vides, ils sont choisis automatiquement.

**TLS** définit le mode de chiffrement et la vérification du certificat du serveur. Vous pouvez également indiquer un certificat CA, un certificat
client et une clé client. Les clés protégées par une phrase secrète ne sont pas prises en charge.

## Options

Les options s’appliquent à une seule source de données.

![La page Options](source-options)

| Option | Description |
| --- | --- |
| **Lecture seule** | Bloque toutes les instructions qui modifient les données ou la structure |
| **Demander avant de modifier** | Affiche chaque modification et l’exécute après confirmation |
| **Transactions** | Détermine si les instructions sont validées automatiquement ou manuellement |
| **Délai de connexion** | Durée d’attente lorsqu’un serveur ne répond pas |
| **Limite de temps** | Arrête les requêtes qui dépassent cette durée. Les exports et les imports ne sont pas limités |
| **Maintenir la connexion** | Envoie une requête à intervalles réguliers pour éviter que les pare-feu ne ferment la connexion |
| **Déconnexion auto** | Ferme la connexion si elle n’a pas été utilisée pendant la durée indiquée |
| **Fuseau horaire** | Fuseau horaire dans lequel les heures sont affichées |
| **SQL de démarrage** | SQL exécuté au début de chaque session, par exemple `SET ROLE reader` |

: La lecture seule évite les modifications accidentelles. Pour empêcher toute modification, connectez-vous avec un utilisateur de base de données qui
n’a pas le droit d’écriture. Le SQL de démarrage est enregistré sans chiffrement. N’y saisissez donc pas de mot de passe.

## Plusieurs bases de données sur un serveur

Une seule source de données suffit pour un serveur PostgreSQL ou SQL Server qui contient plusieurs bases de données. Choisissez les bases à afficher
[dans l’explorateur](explorer#choose-schemas).

## Requêtes sur plusieurs sources de données
where: + > Plusieurs sources de données
for: Bases de données SQL, lecture seule

Ce type de source de données, appelé source jointe, lit les données d’autres sources de données. Une même requête peut ainsi utiliser des tables de
chacune d’elles.

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Une source jointe nommée all et une requête sur deux bases de données](joined)

Placez le nom de la source de données devant celui de la table. Si aucune base de données n’est définie pour une source de données MySQL, écrivez
`crm.db.table`.

: Les conditions qui portent sur une seule table sont évaluées par le serveur de cette table. ripgrip charge au maximum 2 000 000 de lignes par table.
Les nombres décimaux sont convertis en nombres à virgule flottante.

## Bases de données dans AWS
where: + > Rechercher dans un compte AWS

Choisissez un profil AWS et les régions à parcourir. ripgrip affiche les bases de données RDS, Aurora, ElastiCache et DynamoDB trouvées, puis ajoute
celles que vous cochez. AWS ne fournit ni les mots de passe ni les serveurs SSH. Vous devez les saisir vous-même.

## Dossiers et ordre

Le bouton **+** de l’explorateur permet de créer des dossiers. Faites glisser une source de données dans un dossier pour l’y ranger, ou vers le haut
ou le bas pour changer l’ordre.

Pour partager une source de données, sélectionnez-la et appuyez sur {=secondary-c}. L’autre personne peut coller le texte copié dans son explorateur.
Ce texte ne contient pas le mot de passe.
