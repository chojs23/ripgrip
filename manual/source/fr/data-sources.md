# Sources de données
Une source de données est une connexion enregistrée : où se trouve la base, qui se connecte et avec quelles précautions.

![La fenêtre des sources de données, page Général](source-general)

## En ajouter une
menu: Fichier > Sources de données
key: sources

Cliquez sur **+** et choisissez le type de base. Si vous avez une URL, collez-la dans **URL** : les autres champs se remplissent
d’eux-mêmes. Les URL JDBC et `mongodb+srv` conviennent aussi.

Les mots de passe vont dans le trousseau du système : Trousseaux d’accès sous macOS, Gestionnaire d’identification sous Windows, GNOME
Keyring ou KWallet sous Linux. Si **Enregistrer les mots de passe dans le trousseau du système** n’est pas coché, ripgrip les redemande
après chaque démarrage.

La couleur marque tout ce qui appartient à la source de données. Le rouge pour la production est une bonne habitude.

## SSH et TLS

Remplissez **Serveur SSH** si la base n’est accessible que par une autre machine. ripgrip utilise les clés, l’agent et la configuration de
votre commande `ssh`, y compris `~/.ssh/config`. Le serveur doit déjà être un hôte connu : connectez-vous donc une fois avec `ssh` dans un
terminal.

![La page SSH/TLS](source-ssh)

Le port SSH et le port local sont choisis automatiquement si vous les laissez vides.

**TLS** détermine si la connexion est chiffrée et si le certificat est vérifié. Vous pouvez indiquer votre propre certificat CA, un
certificat client et sa clé. Les clés protégées par une phrase secrète ne fonctionnent pas ici.

## Options

Elles ne concernent que cette source de données. Toutes peuvent rester telles quelles.

![La page Options](source-options)

| Option | Effet |
| --- | --- |
| **Lecture seule** | Refuse tout ce qui modifie les données ou la structure |
| **Demander avant de modifier** | Montre chaque modification et attend votre réponse |
| **Transactions** | Valide chaque instruction d’office, ou attend votre validation |
| **Délai de connexion** | Temps d’attente quand un serveur ne répond pas |
| **Limite de temps** | Arrête les requêtes plus longues. Les exports et les imports n’ont pas de limite |
| **Maintenir la connexion** | Envoie de temps en temps une petite requête pour qu’un pare-feu ne coupe pas la connexion |
| **Déconnexion auto** | Ferme les connexions qui ne servent plus |
| **Fuseau horaire** | Affiche les heures dans un autre fuseau que celui du serveur |
| **SQL de démarrage** | S’exécute au début de chaque session, par exemple `SET ROLE reader` |

: La lecture seule protège des erreurs. Contre un acte volontaire, il faut un utilisateur de base de données sans droit d’écriture. Le SQL de
démarrage est enregistré en clair : n’y mettez pas de mot de passe.

## Plusieurs bases sur un serveur

PostgreSQL, SQL Server et d’autres ont plusieurs bases de données par serveur. Laissez **Base de données** tel quel et choisissez dans
l’explorateur [celles que vous voulez voir](explorer#choose-schemas).

## Interroger plusieurs sources à la fois
where: + > Plusieurs sources de données
for: Bases de données SQL, en lecture seulement

Une source jointe n’a pas de serveur à elle. Elle permet à une requête de lire dans plusieurs autres sources :

```sql
> SELECT c.name, l.level
> FROM shop.customers c
>   JOIN crm.levels l ON l.customer = c.id;|>
```

![Une source jointe nommée all, et une requête sur deux bases](joined)

Le nom de la source de données vient d’abord, puis la table. Si une source MySQL n’a pas de base indiquée, écrivez `crm.db.table`.

: Les conditions sur une seule table sont évaluées par son serveur. Jusqu’à 2 000 000 de lignes sont lues par table. Les décimaux deviennent
des nombres à virgule flottante au passage.

## Bases de données dans AWS
where: + > Rechercher dans un compte AWS

Choisissez un profil de votre configuration AWS et les régions à parcourir. ripgrip liste les bases de RDS, Aurora, ElastiCache et DynamoDB,
et ajoute celles que vous cochez. AWS ne donne ni les mots de passe ni les serveurs SSH : à vous de les compléter.

## Dossiers et ordre

Le **+** de l’explorateur crée aussi des dossiers. Glissez-y des sources de données, ou changez leur ordre de la même façon. Pour transmettre
une source de données, copiez-la avec {=secondary-c}, et l’autre personne colle le texte dans son explorateur. Le mot de passe n’y figure pas.
