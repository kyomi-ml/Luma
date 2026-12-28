FROM node:24-bookworm-slim
WORKDIR /app
RUN mkdir /data && chown node:node /data
COPY --chown=node:node server.mjs store.mjs auth.mjs input.mjs uploads.mjs widget-network.mjs circle.mjs admin.mjs diagnostics.mjs verify-backup.mjs container.mjs ./
USER node
ENV NOCTLUME_DATA=/data PORT=8787
VOLUME ["/data"]
EXPOSE 8787
HEALTHCHECK --interval=15s --timeout=4s --start-period=5s --retries=3 CMD ["node","-e","fetch('http://127.0.0.1:8787/healthz').then(async r=>{if(!r.ok||!(await r.json()).ok)process.exit(1)}).catch(()=>process.exit(1))"]
CMD ["node","--max-old-space-size=256","container.mjs"]
