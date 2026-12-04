# Security

Out of the box the broker listens on loopback and asks no client to log in: it is a broker for one developer's machine.
Everything below is off until you turn it on.

## Logging in (SASL)

```sh
doze-kafka --sasl-mechanisms PLAIN,SCRAM-SHA-256,SCRAM-SHA-512 --sasl-users-file users.txt
```

- **Mechanisms:** `PLAIN`, `SCRAM-SHA-256` and `SCRAM-SHA-512`, comma separated. A SCRAM mechanism's credentials are
  made from each user's password at start (4096 iterations).
- **Users given at start** are applied at every start and never stored; they cannot be changed over the Kafka API:
  - `--sasl-user user:password`, repeatable (split at the first colon). Passwords show in `ps`, so prefer:
  - `--sasl-users-file FILE`: one `user:password` a line; blank lines and lines starting with `#` are skipped. The broker
    warns if the file can be read by group or others.
  - `DOZE_KAFKA_SASL_USERS`: `user:password` pairs separated by commas.
- **Users made over the API** (AlterUserScramCredentials, as `kafka-configs --alter --entity-type users` does) are
  stored in the data directory and survive restarts. They log in with SCRAM only: not with PLAIN, and not to the schema
  registry.
- With SASL on, somebody must be able to log in: a start with no user from any of these, and none stored, is refused.
- A failed login is answered after `--sasl-failed-login-delay` (100 ms, Kafka's
  `connection.failed.authentication.delay.ms`; at most 10 s), which makes guessing slow.
- The user name `__console` is reserved.

## Who may do what (ACLs)

ACLs work as in Kafka's own authorizer: super users are always allowed; otherwise an ACL that denies wins over one that
allows; otherwise the default applies. Topics, groups, the cluster and transactional ids can have ACLs that are
checked (ACLs on delegation tokens and users are stored and never checked), with `LITERAL` or `PREFIXED` names, managed with Kafka's tools (`kafka-acls`) or from the console's Access
page.

| Flag | Default | |
|---|---|---|
| `--acl-default allow\|deny` | `allow` | what a resource no ACL covers allows |
| `--acl-super-user Type:name` | none | a principal ACLs never refuse, such as `User:admin` (repeatable) |

The default differs from Kafka's on purpose: with `allow`, a broker that has no ACLs refuses nothing, which is what
most local development wants, and ACLs you create are still enforced. With SASL on, `allow` also lets every logged-in
user manage users and ACLs; only a super user may change a super user's credential, so name your administrators with
`--acl-super-user`. For a broker that several people share, use `--acl-default deny` with ACLs, as in Kafka.

A connection that has not logged in is `User:ANONYMOUS`.

## Delegation tokens

Off unless `--delegation-token-secret-key` (or `DOZE_KAFKA_DELEGATION_TOKEN_SECRET_KEY`) gives the key they are signed
with. A token lives `--delegation-token-expiry-time` (24h) from its making or last renewal, and at most
`--delegation-token-max-lifetime` (168h); expired ones are removed every `--delegation-token-expiry-check-interval` (1h).
Tokens are used over SASL only, and a new key voids them all.

## TLS

```sh
doze-kafka --tls-cert cert.pem --tls-key key.pem
```

- `--tls-cert`: a PEM certificate chain, leaf first. `--tls-key`: its private key, PEM, PKCS#8, SEC1 or RSA, not
  encrypted. Both or neither.
- TLS 1.2 and 1.3. Every client must then connect with TLS.
- The schema registry is served over TLS with the same certificate (`--schema-registry-tls=false` keeps it plain).
- The broker warns if the key file can be read by group or others.
- TLS is in the full build; the standalone build has none.

## The console

The [console](console.md) has no login and acts as a super user, so it is as open as the machine it is reached from:

- It listens on `127.0.0.1:9093`, this machine only.
- It answers only requests for `localhost`, an IP address, or a host you name with `--console-allow-host`, which keeps
  web pages on other sites from reaching it through DNS rebinding.
- A console served beyond loopback in front of a broker you protected (SASL, TLS or ACLs on, or Kafka itself kept on
  loopback) would be a wider door than the broker, so that start is refused unless you say `--console-unprotected`.
- In front of an open broker, a console beyond loopback stops answering other machines while the broker has any ACL.
- The [Lab](lab.md) is off by default when the console is served beyond loopback.
- `--console=false` turns it off. On a machine you share, do.

## Files

`meta.redb` holds stored SCRAM credentials: the broker keeps it readable by its owner only, and warns if it cannot.
