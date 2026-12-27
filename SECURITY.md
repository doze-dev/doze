# Security

## Reporting a vulnerability

Please report a vulnerability privately, through GitHub: open this repository's **Security** tab and choose
**Report a vulnerability**. The report reaches the maintainers only, and we discuss and fix it with you there before
anything is public.

Please do not open a public issue, pull request or discussion for a vulnerability.

A useful report says:

- what is affected (the doze version or commit, and the operating system);
- how to reproduce it, as a series of steps or a small doze.hcl;
- what an attacker could do with it.

## What is in scope

doze runs on a developer's own machine. Of most concern is anything that lets someone other than that developer
reach or control it: a service answering beyond the machine when it should not, a module or download that is not
what the signed registry says it is, the root helpers that serve `.doze` names doing more than that, or the local
certificate authority's key leaving the machine.

doze's local-development defaults are not vulnerabilities in themselves: for example, doze-cloud accepting any access
key, or logging IAM refusals rather than enforcing them, until you switch either on.

## Who on the computer can read what doze keeps

Only the person doze runs as, and an administrator. Everything is in `~/.doze`, a folder no other account can open; the
files in it have ordinary modes, because the folder is what keeps others out. A home that an older doze left open to read
is closed the next time doze, its app or one of its daemons starts. Nothing is encrypted beyond what the disk is.

doze does not change:

- a home that `DOZE_HOME` puts elsewhere, which may be a folder of yours. The folders doze makes in it are private; the
  few files it writes beside them (the `.doze` names and their ports, the time of the last update check) are not;
- a link in the place of `~/.doze`: close the folder it leads to yourself (`chmod 700`);
- a project folder that `data_dir` points at. The data, the logs and the state doze puts in it are private.

## Supported versions

Fixes go into the latest release. doze is in beta; there are no long-term support branches yet.
