# steel_ui — the Node SSR frontend tier that fronts steel_online.
#
# `npm run build` emits dist/server/server.js (a fetch handler) plus dist/client;
# server.mjs binds them to a port and serves the static assets. Every route arrives
# server-rendered, which is what makes the site indexable.
#
# Build context is this directory:
#   docker build -t steel_ui ./steel_ui

FROM node:26-alpine AS builder

WORKDIR /app

COPY package.json package-lock.json ./
RUN npm ci

COPY . .

# Vite inlines `import.meta.env.VITE_*` at build time, and the browser is what calls the
# API — so these must be URLs reachable from the *user's* machine, not compose service
# names. Defaults match steel_ui/src/api/client.ts.
ARG VITE_ONLINE_API_BASE_URL="http://127.0.0.1:8080"
ARG VITE_LOCAL_API_BASE_URL="http://127.0.0.1:1421"
ENV VITE_ONLINE_API_BASE_URL=$VITE_ONLINE_API_BASE_URL
ENV VITE_LOCAL_API_BASE_URL=$VITE_LOCAL_API_BASE_URL

RUN npm run build

FROM node:26-alpine AS runtime

WORKDIR /app
ENV NODE_ENV=production

# node_modules comes from the builder rather than a second `npm ci --omit=dev`: srvx,
# which server.mjs imports, is a transitive dependency of the Start plugin and is easy
# to prune away by accident.
COPY --from=builder /app/node_modules ./node_modules
COPY --from=builder /app/dist ./dist
COPY --from=builder /app/server.mjs ./server.mjs
COPY --from=builder /app/package.json ./package.json

USER node
EXPOSE 3000
ENV PORT=3000 HOST=0.0.0.0

CMD ["node", "server.mjs"]
