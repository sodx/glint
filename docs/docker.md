# Docker and remote machines

Code in a container has no global `glint()`, and 127.0.0.1 there is the container itself. Run
`glint docker` in the project folder: it writes a copy of the SDKs to `~/.glint/sdk/container` and
prints what to add to the service in `docker-compose.yml`:

```yaml
    volumes:
      - /Users/me/.glint/sdk/container:/opt/.glint/sdk:ro
    environment:
      GLINT_URL: http://host.docker.internal:23600
      GLINT_PROJECT: shop
      GLINT_PATH_MAP: /var/www/html:/Users/me/shop
      PHP_INI_SCAN_DIR: ":/opt/.glint/sdk/php/conf.d"
    extra_hosts:
      - host.docker.internal:host-gateway
```

Then `glint()` works in PHP, Python and Node in the container, and uncaught errors arrive as they
do on the Mac. `GLINT_PROJECT` names the git repository, which a path like `/var/www/html` does
not tell. `GLINT_PATH_MAP` maps the container folder to this one, so stack frames and Open in
editor point at the files here. `--run` prints `docker run` flags and `--devcontainer` a
devcontainer.json snippet. Inside a container the SDKs try `http://host.docker.internal:23600`
when `GLINT_URL` is not set.

Docker Desktop on a Mac or Windows passes `host.docker.internal` to this machine's 127.0.0.1, so
nothing else is needed: leave `remote_addr` off. It is for Linux hosts and other machines. On Linux
the container reaches the Docker bridge instead (the bridge address is not reachable from Docker
Desktop's containers): set `remote_addr = "172.17.0.1:23600"` in
`~/.glint/config.toml` and restart glintd. That listener only takes events; it cannot be used to
read them.

## A container you cannot recreate

When a wrapper tool writes the compose files, or recreating the container needs a login,
`glint docker --live <container>` puts Glint into the running container instead (PHP only). It
copies the SDK to `/opt/.glint/sdk`, writes `/opt/.glint/live.php` (which sets `GLINT_URL`,
`GLINT_PROJECT` and `GLINT_PATH_MAP` unless the environment has them, then loads the SDK), adds
`99-glint.ini` with `auto_prepend_file` to each of PHP's ini folders, and reloads Apache
(`apachectl -k graceful`) or php-fpm (`USR2`) so running requests finish first. The path map
defaults to the container's bind mounts, so the web root and every mounted plugin or theme open
here; `--path-map /var/www/html:/Users/me/site` overrides it.

`glint docker --live <container> --undo` removes those files and reloads again. Recreating the
container removes them too. What was written is recorded in `~/.glint/docker-live.json`.

Over SSH, keep glintd on the Mac and open a reverse tunnel, `ssh -R 23600:127.0.0.1:23600 devbox`
(or `RemoteForward 23600 127.0.0.1:23600` in `~/.ssh/config`, which VS Code Remote SSH also
reads). `glint docker --ssh devbox` prints how to copy the SDK there and what to put in the remote
shell profile.

[Back to the README](../README.md)
