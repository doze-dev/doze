const db = connect(process.env.DATABASE_URL);
const { REDIS_URL: cache, PORT = "3000" } = process.env;
