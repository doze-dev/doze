package main

import "os"

func main() {
	_ = os.Getenv("PGHOST")
	_ = os.Getenv("POSTGRES_URL")
	_ = os.Getenv("REDIS_URL")
	_ = os.Getenv("TEMPORAL_ADDRESS")
	_ = os.Getenv("MONGODB_URI")
	_ = os.Getenv("MYSQL_URL")
}
