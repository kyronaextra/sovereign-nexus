FROM node:26-alpine
WORKDIR /app
COPY package.json server.mjs routes.mjs ./
COPY lib ./lib
COPY contracts ./contracts
USER node
EXPOSE 8080
CMD ["node", "server.mjs"]
