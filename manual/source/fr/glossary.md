# Glossaire

Clé étrangère virtuelle #virtual-foreign-key
: Lien entre deux tables qui n’existe [que dans ripgrip](tables#follow).

Console
: Texte SQL enregistré qui appartient à une source de données. Voir [Console de requêtes](console).

DDL
: Data Definition Language, langage de définition de données. SQL qui crée les tables, les vues et les autres objets.

Dialecte #dialect
: Variante de SQL propre à une base de données. ripgrip la sélectionne d’après le type de la source de données.

Dossier attaché #attached-folder
: Dossier de votre ordinateur qui apparaît dans le panneau [Fichiers](files#folders).

Envoi #submit
: Enregistrement des modifications en attente dans la base de données.

Instruction #statement
: Commande SQL complète, terminée par un point-virgule.

MCP
: Model Context Protocol. Protocole par lequel les outils d’IA accèdent à d’autres programmes. Voir [Serveur MCP](mcp).

Modèle #template
: Fragment de SQL avec des emplacements, que vous insérez en saisissant [son nom](editor#templates).

Modifications en attente #pending-changes
: Modifications d’une table que vous n’avez pas encore [envoyées](editing#submit).

Paramètre #parameter
: Emplacement dans une requête, par exemple `:name`, dont vous saisissez la valeur [au moment de l’exécution](console#parameters).

Plan d’exécution #plan
: Étapes que suit le serveur pour exécuter une requête. Voir [Plans d’exécution](plans).

Schéma #schema
: Groupe de tables portant un nom dans une base de données. Dans MySQL, un schéma équivaut à une base de données.

Session
: Connexion au serveur avec ses propres réglages, tables temporaires et transaction.

Source de données #data-source
: Connexion enregistrée à une base de données. Voir [Sources de données](data-sources).

Source jointe #joined-data-source
: Source de données qui lit [plusieurs autres sources de données](data-sources#joined) dans une même requête.

Transaction
: Groupe d’instructions que vous validez ou annulez ensemble.

Verrou #lock
: Mécanisme qui empêche d’autres sessions de modifier une table ou une ligne en même temps. Voir [Verrous](status#locks).
