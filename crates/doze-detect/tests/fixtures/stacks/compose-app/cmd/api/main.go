package main

import (
	"os"

	"github.com/jackc/pgx/v5"
)

func main() {
	_ = os.Getenv("DATABASE_URL")
	_ = os.Getenv("REDIS_ADDR")
	_ = os.Getenv("PORT")
}
