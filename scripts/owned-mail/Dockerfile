ARG BASE_IMAGE
FROM ${BASE_IMAGE}
WORKDIR /app
COPY --chown=node:node scripts/owned-mail ./scripts/owned-mail
USER node
ENTRYPOINT ["node", "scripts/owned-mail/server.mjs"]
