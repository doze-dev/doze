This is a backup that doze made of a project's data. It may hold passwords and people's data:
treat it as you would the database itself.

To put it back:      doze restore --from <this file>    in the project's folder
To see what is in it: tar xOf <this file> manifest.json

It is a plain tar. manifest.json says what each entry is, its size and its SHA-256.

  <block>/<volume>.tar.gz   a container's volume, with its owners, rights and times
  <block>/data.tar.gz       the folder of a module or an app

Without doze, a volume goes back into an empty one of any containers engine like this:

  tar xf <this file> db/data.tar.gz
  docker run --rm -i -v my-volume:/v/data alpine tar xzf - -C /v < db/data.tar.gz

The files are a database's own, as they were while it was stopped. They open in the same
major version of the image that manifest.json names.
