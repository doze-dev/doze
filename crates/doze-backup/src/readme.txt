This is a backup that doze made of a project's data. It may hold passwords and people's data:
treat it as you would the database itself.

To put it back:       doze restore --from <this file>    in the project's folder
To see what is in it: tar xOf <this file> manifest.json

It is a plain tar. manifest.json, its last entry, says which entry is which part of which block,
its size and its SHA-256.

  <n>-<block>-<volume>.tar.gz   a container's volume, with its owners, rights and times
  <n>-<block>-data.tar.gz       the folder of a module or an app

Without doze, a volume goes back into an empty one of any containers engine like this, here for
the volume `data` (the first word of each path in the entry, so the last of the mount):

  tar xf <this file> 1-db-data.tar.gz
  docker run --rm -i -v my-volume:/v/data alpine tar xzf - -C /v < 1-db-data.tar.gz

The files are a database's own, as they were while it was stopped. They open in the same
major version of the image that manifest.json names.

Not in it: sockets, pipes and devices of a folder, and extended attributes and access control
lists (what a file has beside its owner, group and rights), but for the capabilities of a
program in a volume.

This is not for a volume in which another containers engine keeps its images and containers
(/var/lib/docker of a Docker in a container): its storage lives by what is left out here.
