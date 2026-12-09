FROM node:22-bookworm-slim
ENV NODE_ENV=production \
    LIXH_BROWSER_GATEWAY_HOST=0.0.0.0 \
    LIXH_BROWSER_GATEWAY_PORT=4319
WORKDIR /app
COPY --chown=node:node src ./src
USER node
EXPOSE 4319
CMD ["node", "src/index.mjs"]
